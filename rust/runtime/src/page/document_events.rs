use crate::{
    access::AccessHost,
    controls::{
        Point,
        actions::Tap,
        batch::{Change, Input, LiveScrollStep, TimedInput},
        chain::Router,
        wheel::Phase,
    },
    identity::InstanceId,
    layout::{
        box_model::Size,
        page::TextHost,
        tree::Kind,
    },
    model::Trust,
    page::{Page, Surface},
    session::{Input as Argument, Session},
    values::Result,
};

const LIVE_SCROLL_HANDLER: &str = "liveScroll";
const WINDOW_INPUT_HANDLER: &str = "windowInput";
const WHEEL_REST: f64 = 0.1;

#[derive(Default)]
pub(super) struct DocumentEvents {
    live_scroll: Option<LiveScroll>,
    window_scroll: Option<WindowScroll>,
    window_scroll_phased: bool,
    window_scroll_rests_override: Option<bool>,
}

struct LiveScroll {
    identity: InstanceId,
    precise: bool,
    held: bool,
    offset: f64,
    id: String,
    rest_at: f64,
}

#[derive(Clone, Copy)]
struct WindowScroll {
    point: Point,
    rest_at: Option<f64>,
}

fn contains_point(viewport: Size, point: Point) -> bool {
    viewport.width > 0.
        && viewport.height > 0.
        && point.x >= 0.
        && point.y >= 0.
        && point.x < viewport.width
        && point.y < viewport.height
}

fn phase_name(phase: Phase) -> &'static str {
    match phase {
        Phase::None => "",
        Phase::Began => "began",
        Phase::Changed | Phase::MayBegin => "changed",
        Phase::Ended => "ended",
        Phase::Cancelled => "cancelled",
    }
}

fn announces_window_input(event: Input<'_>) -> bool {
    matches!(
        event,
        Input::Press { .. }
            | Input::ClickPress { .. }
            | Input::ContextMenu { .. }
            | Input::Wheel { .. }
            | Input::CancelScroll
            | Input::Hover { content_changed: false, .. }
    )
}

impl Page<'_> {
    pub(super) fn document_events_due(&self) -> Option<f64> {
        let live_due = self.document_events.live_scroll.as_ref().and_then(|scroll| {
            if self
                .live_scroll_target(scroll.identity)
                .is_some_and(|(_, offset, _)| offset != scroll.offset)
            {
                Some(self.surface.now)
            } else {
                (!self.holds_live_scroll()).then_some(scroll.rest_at)
            }
        });
        match (
            live_due,
            self.document_events
                .window_scroll
                .and_then(|scroll| scroll.rest_at),
        ) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (Some(a), None) | (None, Some(a)) => Some(a),
            (None, None) => None,
        }
    }

    pub fn take_user_turned(&mut self) -> bool {
        std::mem::take(&mut self.user_turned)
    }

    pub fn holds_live_scroll(&self) -> bool {
        self.document_events.live_scroll.as_ref().is_some_and(|live| live.precise)
            && self.interaction.as_ref().is_some_and(|state| state.controls.has_fingers_on_trackpad())
    }

    pub fn owes_document_events(&self, now: f64) -> bool {
        self.document_events_due().is_some_and(|due| due < now)
    }

    fn hears_window_input(&self, surface: Surface) -> bool {
        (!surface.host_window_input || surface.host_row_tracks)
            && self.session.trust() == Trust::App
            && self.session.has_handler(WINDOW_INPUT_HANDLER)
    }

    fn hears_live_scroll(&self) -> bool {
        self.session.has_handler(LIVE_SCROLL_HANDLER)
    }

    fn dispatch_document_event(
        &mut self,
        name: &str,
        args: &[Argument<'_>],
        present: bool,
        surface: Surface,
        host: &mut (impl TextHost + AccessHost),
    ) -> Result<bool> {
        let before = self.session.revision();
        self.session.tell(name, args)?;
        let changed = before != self.session.revision();
        if changed && present {
            let captured = self
                .interaction
                .as_ref()
                .map(|state| state.controls.capture(&mut self.session));
            self.present_with_field(surface, host, false, None, captured)?;
            self.leave_unseen_focus(host)?;
        }
        Ok(changed)
    }

    fn report_window_button(
        &mut self,
        kind: &str,
        point: Point,
        surface: Surface,
        host: &mut (impl TextHost + AccessHost),
    ) -> Result<()> {
        let over = contains_point(surface.viewport, point);
        let args = [
            Argument::Text(kind),
            Argument::Double(0.),
            Argument::Double(0.),
            Argument::Text(""),
            Argument::Bool(false),
            Argument::Bool(over),
            Argument::Bool(false),
        ];
        self.dispatch_document_event(WINDOW_INPUT_HANDLER, &args, true, surface, host)?;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn report_window_scroll(
        &mut self,
        dx: f64,
        dy: f64,
        phase: Phase,
        precise: bool,
        point: Point,
        momentum: bool,
        surface: Surface,
        host: &mut (impl TextHost + AccessHost),
    ) -> Result<()> {
        let rtl_dx = if surface.right_to_left && dx != 0. { -dx } else { dx };
        let over = contains_point(surface.viewport, point);
        let args = [
            Argument::Text("scroll"),
            Argument::Double(rtl_dx),
            Argument::Double(dy),
            Argument::Text(phase_name(phase)),
            Argument::Bool(precise),
            Argument::Bool(over),
            Argument::Bool(momentum),
        ];
        self.dispatch_document_event(WINDOW_INPUT_HANDLER, &args, true, surface, host)?;
        Ok(())
    }

    fn hold_window_scroll(&mut self, point: Point, time: f64, rests: bool) {
        self.document_events.window_scroll = Some(WindowScroll {
            point,
            rest_at: rests.then_some(time + Router::TIMEOUT),
        });
    }

    fn end_window_scroll(
        &mut self,
        phase: Phase,
        surface: Surface,
        host: &mut (impl TextHost + AccessHost),
    ) -> Result<()> {
        let Some(scroll) = self.document_events.window_scroll.take() else {
            return Ok(());
        };
        self.report_window_scroll(0., 0., phase, true, scroll.point, false, surface, host)
    }

    fn announce_window_input(
        &mut self,
        input: TimedInput<'_>,
        surface: Surface,
        host: &mut (impl TextHost + AccessHost),
    ) -> Result<()> {
        if let Input::HostRests(rests) = input.event {
            self.document_events.window_scroll_rests_override = Some(rests);
            return Ok(());
        }
        if !self.hears_window_input(surface) {
            self.document_events.window_scroll = None;
            return Ok(());
        }
        let rests = self.document_events.window_scroll_rests_override.unwrap_or(true);
        match input.event {
            Input::Press { point } | Input::ClickPress { point, .. } => {
                self.end_window_scroll(Phase::Ended, surface, host)?;
                self.report_window_button("press", point, surface, host)?;
            }
            Input::ContextMenu { point, .. } => {
                self.end_window_scroll(Phase::Ended, surface, host)?;
                self.report_window_button("menu", point, surface, host)?;
            }
            Input::Hover {
                point,
                content_changed: false,
                ..
            } => {
                if self
                    .document_events
                    .window_scroll
                    .is_some_and(|scroll| scroll.point != point)
                {
                    self.end_window_scroll(Phase::Ended, surface, host)?;
                }
            }
            Input::CancelScroll => {
                self.end_window_scroll(Phase::Cancelled, surface, host)?;
            }
            Input::Wheel {
                point,
                dx,
                dy,
                phase,
                momentum,
                precise,
                ..
            } => {
                let is_momentum = momentum != Phase::None;
                let phased = phase != Phase::None;
                let next_phased =
                    phased || is_momentum && self.document_events.window_scroll_phased;
                let was_phased = std::mem::replace(
                    &mut self.document_events.window_scroll_phased,
                    next_phased,
                );
                if precise && !is_momentum && !surface.host_row_tracks {
                    match phase {
                        Phase::Ended | Phase::Cancelled => {
                            let unphased_lift = !was_phased && (dx, dy) == (0., 0.);
                            if unphased_lift {
                                self.end_window_scroll(phase, surface, host)?;
                            } else {
                                self.document_events.window_scroll = None;
                                self.report_window_scroll(
                                    dx, dy, phase, true, point, false, surface, host,
                                )?;
                            }
                        }
                        Phase::Began => {
                            self.hold_window_scroll(point, input.time, rests);
                            self.report_window_scroll(
                                dx,
                                dy,
                                Phase::Began,
                                true,
                                point,
                                false,
                                surface,
                                host,
                            )?;
                        }
                        Phase::None | Phase::Changed | Phase::MayBegin => {
                            let reported = if self.document_events.window_scroll.is_none() {
                                Phase::Began
                            } else {
                                Phase::Changed
                            };
                            self.hold_window_scroll(point, input.time, rests);
                            self.report_window_scroll(
                                dx, dy, reported, true, point, false, surface, host,
                            )?;
                        }
                    }
                } else {
                    let reported = if is_momentum { Phase::None } else { phase };
                    self.report_window_scroll(
                        dx,
                        dy,
                        reported,
                        precise,
                        point,
                        is_momentum,
                        surface,
                        host,
                    )?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn deliver_batch(
        &mut self,
        batch: &[TimedInput<'_>],
        surface: Surface,
        host: &mut (impl TextHost + AccessHost),
        tap: &mut impl FnMut(u32, Option<Point>, bool) -> Tap,
        changes: &mut Vec<Change>,
    ) -> Result<()> {
        if self.takes_rows(batch) {
            self.control_rows(batch, surface, host, tap)?;
        } else {
            self.control(batch, surface, host, tap)?;
        }
        if let Some(state) = &self.interaction {
            changes.extend_from_slice(state.controls.changes());
        }
        Ok(())
    }

    fn deliver_inputs(
        &mut self,
        inputs: &[TimedInput<'_>],
        surface: Surface,
        host: &mut (impl TextHost + AccessHost),
        mut tap: impl FnMut(u32, Option<Point>, bool) -> Tap,
    ) -> Result<()> {
        let mut wheels = inputs.iter().filter(|input| matches!(input.event, Input::Wheel { .. }));
        let (Some(&wheel), None) = (wheels.next(), wheels.next()) else {
            return self.deliver_parts(inputs, surface, host, tap);
        };
        self.session.take_pass();
        self.deliver_parts(inputs, surface, host, &mut tap)?;
        let mut kept = Vec::new();
        while self.session.take_pass()
            && let Some(state) = &mut self.interaction
            && state.controls.leave_wheel(&mut kept)
        {
            self.deliver_parts(&[wheel], surface, host, &mut tap)?;
        }
        if let Some(state) = &mut self.interaction {
            state.controls.end_leaving(kept);
        }
        Ok(())
    }

    fn deliver_parts(
        &mut self,
        inputs: &[TimedInput<'_>],
        surface: Surface,
        host: &mut (impl TextHost + AccessHost),
        mut tap: impl FnMut(u32, Option<Point>, bool) -> Tap,
    ) -> Result<()> {
        if self.session.document().facts().has_pager
            && inputs.len() > 1
            && inputs
                .iter()
                .any(|input| matches!(input.event, Input::Wheel { .. }))
        {
            let mut changes = Vec::new();
            let mut start = 0;
            for (index, input) in inputs.iter().enumerate() {
                if matches!(input.event, Input::Wheel { .. }) {
                    if start < index {
                        self.deliver_batch(
                            &inputs[start..index],
                            surface,
                            host,
                            &mut tap,
                            &mut changes,
                        )?;
                    }
                    let mut one_surface = surface;
                    one_surface.now = input.time;
                    self.deliver_batch(
                        &inputs[index..=index],
                        one_surface,
                        host,
                        &mut tap,
                        &mut changes,
                    )?;
                    start = index + 1;
                }
            }
            if start < inputs.len() {
                self.deliver_batch(&inputs[start..], surface, host, &mut tap, &mut changes)?;
            }
            if let Some(state) = &mut self.interaction {
                state.controls.report(changes);
            }
            return Ok(());
        }
        if self.takes_rows(inputs) {
            self.control_rows(inputs, surface, host, tap)
        } else {
            self.control(inputs, surface, host, tap)
        }
    }

    pub(super) fn step_window_inputs(
        &mut self,
        inputs: &[TimedInput<'_>],
        surface: Surface,
        host: &mut (impl TextHost + AccessHost),
        mut tap: impl FnMut(u32, Option<Point>, bool) -> Tap,
    ) -> Result<()> {
        for input in inputs {
            if let Input::HostRests(rests) = input.event {
                self.document_events.window_scroll_rests_override = Some(rests);
            }
        }
        let overheard = inputs.iter().find_map(|input| match input.event {
            Input::Overheard(only) => Some(only),
            _ => None,
        });
        if !self.hears_window_input(surface) {
            self.document_events.window_scroll = None;
        } else if let Some(only) = overheard {
            for &input in inputs {
                let is_told = matches!(input.event, Input::Press { .. } | Input::ClickPress { .. } | Input::ContextMenu { .. } | Input::Wheel { .. });
                if only || !is_told {
                    self.announce_window_input(input, surface, host)?;
                }
            }
        }
        if overheard == Some(true) {
            return Ok(());
        }
        if overheard.is_some() || !self.hears_window_input(surface) {
            return self.deliver_inputs(inputs, surface, host, tap);
        }
        let announcements = inputs
            .iter()
            .filter(|input| announces_window_input(input.event))
            .count();
        if announcements <= 1 {
            for &input in inputs {
                if matches!(input.event, Input::HostRests(_))
                    || announces_window_input(input.event)
                {
                    self.announce_window_input(input, surface, host)?;
                }
            }
            return self.deliver_inputs(inputs, surface, host, tap);
        }
        let mut changes: Vec<Change> = Vec::new();
        let mut start = 0;
        let mut seen = false;
        for (index, input) in inputs.iter().enumerate() {
            if announces_window_input(input.event) {
                if seen {
                    self.deliver_window_batch(
                        &inputs[start..index],
                        surface,
                        host,
                        &mut tap,
                        &mut changes,
                    )?;
                    start = index;
                }
                seen = true;
            }
        }
        self.deliver_window_batch(&inputs[start..], surface, host, &mut tap, &mut changes)?;
        if let Some(state) = &mut self.interaction {
            state.controls.report(changes);
        }
        Ok(())
    }

    fn deliver_window_batch(
        &mut self,
        batch: &[TimedInput<'_>],
        surface: Surface,
        host: &mut (impl TextHost + AccessHost),
        tap: &mut impl FnMut(u32, Option<Point>, bool) -> Tap,
        changes: &mut Vec<Change>,
    ) -> Result<()> {
        for &input in batch {
            if matches!(input.event, Input::HostRests(_)) || announces_window_input(input.event) {
                self.announce_window_input(input, surface, host)?;
            }
        }
        self.deliver_inputs(batch, surface, host, tap)?;
        if let Some(state) = &self.interaction {
            changes.extend_from_slice(state.controls.changes());
        }
        Ok(())
    }

    fn live_scroll_target(&self, identity: InstanceId) -> Option<(u32, f64, String)> {
        let e = self.layout.live(identity)?;
        if self.layout.layout.tree.n(e).kind != Kind::Scroll {
            return None;
        }
        let offset = self.layout.layout.tree.offset(e).y;
        let id = self.layout.id(&self.session, e);
        Some((e, offset, id))
    }

    #[allow(clippy::too_many_arguments)]
    fn report_live_scroll_event(
        &mut self,
        phase: &str,
        offset: f64,
        id: &str,
        time: f64,
        present: bool,
        surface: Surface,
        host: &mut (impl TextHost + AccessHost),
    ) -> Result<bool> {
        let id_arg = if id.is_empty() {
            Argument::Null
        } else {
            Argument::Text(id)
        };
        let args = [
            Argument::Text(phase),
            Argument::Double(offset),
            id_arg,
            Argument::Double(time),
        ];
        self.dispatch_document_event(LIVE_SCROLL_HANDLER, &args, present, surface, host)
    }

    fn follow_live_scroll(
        &mut self,
        time: f64,
        present: bool,
        surface: Surface,
        host: &mut (impl TextHost + AccessHost),
    ) -> Result<bool> {
        let Some((identity, last_offset)) = self
            .document_events
            .live_scroll
            .as_ref()
            .map(|scroll| (scroll.identity, scroll.offset))
        else {
            return Ok(false);
        };
        let Some((_, offset, id)) = self.live_scroll_target(identity) else {
            return Ok(false);
        };
        if let Some(live) = &mut self.document_events.live_scroll {
            live.id.clone_from(&id);
        }
        if offset == last_offset {
            return Ok(false);
        }
        if let Some(live) = &mut self.document_events.live_scroll {
            live.offset = offset;
        }
        self.report_live_scroll_event("changed", offset, &id, time, present, surface, host)
    }

    fn end_live_scroll(
        &mut self,
        time: f64,
        surface: Surface,
        host: &mut (impl TextHost + AccessHost),
    ) -> Result<bool> {
        if self.document_events.live_scroll.is_none() {
            return Ok(false);
        }
        let mut changed = self.follow_live_scroll(time, true, surface, host)?;
        if changed {
            changed |= self.follow_live_scroll(time, false, surface, host)?;
        }
        let Some(live) = self.document_events.live_scroll.take() else {
            return Ok(changed);
        };
        let (offset, id) = self
            .live_scroll_target(live.identity)
            .map_or((live.offset, live.id), |(_, offset, id)| (offset, id));
        changed |= self.report_live_scroll_event("ended", offset, &id, time, true, surface, host)?;
        Ok(changed)
    }

    pub(super) fn process_live_scrolls(
        &mut self,
        steps: &[LiveScrollStep],
        cancelled: bool,
        surface: Surface,
        host: &mut (impl TextHost + AccessHost),
    ) -> Result<bool> {
        if !self.hears_live_scroll() {
            self.document_events.live_scroll = None;
            return Ok(false);
        }
        let mut changed = false;
        if cancelled {
            changed |= self.end_live_scroll(surface.now, surface, host)?;
        }
        let last_index = steps.len().saturating_sub(1);
        for (index, &step) in steps.iter().enumerate() {
            let is_same = self
                .document_events
                .live_scroll
                .as_ref()
                .is_some_and(|live| live.identity == step.identity && live.precise == step.precise && live.held == step.held);
            let timeout = match (step.held, step.precise) {
                (true, _) => f64::INFINITY,
                (_, true) => Router::TIMEOUT,
                _ => WHEEL_REST,
            };
            if !is_same {
                if let Some(e) = self.layout.live(step.identity) {
                    self.layout.layout.tree.own_scroll(e).offset.y = step.before;
                }
                changed |= self.end_live_scroll(step.time, surface, host)?;
                let Some((_, current_start, id)) = self.live_scroll_target(step.identity) else {
                    continue;
                };
                self.document_events.live_scroll = Some(LiveScroll {
                    identity: step.identity,
                    precise: step.precise,
                    held: step.held,
                    offset: current_start,
                    id: id.clone(),
                    rest_at: step.time + timeout,
                });
                let began_changed = self.report_live_scroll_event(
                    "began",
                    current_start,
                    &id,
                    step.time,
                    true,
                    surface,
                    host,
                )?;
                changed |= began_changed;
                if let Some(e) = self.layout.live(step.identity) {
                    let after_began = self.layout.layout.tree.offset(e).y;
                    let target = step.after + (after_began - step.before);
                    let max = self.layout.layout.tree.max_offset(e);
                    let placed = if step.elastic {
                        target
                    } else {
                        target.clamp(0., max)
                    };
                    let bottom = self.layout.layout.tree.anchors_bottom(e);
                    let scroll = self.layout.layout.tree.own_scroll(e);
                    scroll.offset.y = placed;
                    if bottom {
                        scroll.sticks_to_bottom = placed >= max - 0.5;
                    }
                    if began_changed {
                        self.layout.redraw();
                    }
                }
            } else if steps.len() > 1
                && let Some(e) = self.layout.live(step.identity)
            {
                let max = self.layout.layout.tree.max_offset(e);
                let placed = if step.elastic {
                    step.after
                } else {
                    step.after.clamp(0., max)
                };
                let bottom = self.layout.layout.tree.anchors_bottom(e);
                let scroll = self.layout.layout.tree.own_scroll(e);
                scroll.offset.y = placed;
                if bottom {
                    scroll.sticks_to_bottom = placed >= max - 0.5;
                }
            }
            let present_changed = index < last_index || step.ends_after;
            changed |= self.follow_live_scroll(step.time, present_changed, surface, host)?;
            if let Some(live) = &mut self.document_events.live_scroll {
                live.rest_at = step.time + timeout;
            }
            if step.ends_after {
                changed |= self.end_live_scroll(step.time, surface, host)?;
            }
        }
        if self.has_released_bar() {
            changed |= self.end_live_scroll(surface.now, surface, host)?;
        }
        Ok(changed)
    }

    pub(super) fn has_released_bar(&self) -> bool {
        self.document_events.live_scroll.as_ref().is_some_and(|live| {
            live.held
                && !self
                    .interaction
                    .as_ref()
                    .is_some_and(|state| state.controls.holds_bar_of(self.session.instances(), live.identity))
        })
    }

    pub(super) fn follow_document_events(
        &mut self,
        surface: Surface,
        host: &mut (impl TextHost + AccessHost),
        inclusive_timeout: bool,
    ) -> Result<()> {
        let expired = |due: f64| {
            if inclusive_timeout {
                surface.now >= due
            } else {
                surface.now > due
            }
        };
        let has_window_due = self
            .document_events
            .window_scroll
            .and_then(|scroll| scroll.rest_at)
            .is_some_and(expired);
        let has_live = self.document_events.live_scroll.is_some();
        if !has_window_due && !has_live {
            return Ok(());
        }
        Session::project_with(self, |page| &mut page.session, |page| {
            if has_window_due {
                if page.hears_window_input(surface) {
                    page.end_window_scroll(Phase::Ended, surface, host)?;
                } else {
                    page.document_events.window_scroll = None;
                }
            }
            if let Some((identity, rest_at)) = page
                .document_events
                .live_scroll
                .as_ref()
                .map(|scroll| (scroll.identity, scroll.rest_at))
            {
                if !page.hears_live_scroll() {
                    page.document_events.live_scroll = None;
                } else {
                    let settling = page.interaction.as_ref().is_some_and(|state| {
                        state
                            .controls
                            .is_settling_edge(page.session.instances(), identity)
                    });
                    if page.has_released_bar() || expired(rest_at) && !settling && !page.holds_live_scroll() {
                        page.end_live_scroll(surface.now, surface, host)?;
                    } else {
                        page.follow_live_scroll(surface.now, true, surface, host)?;
                    }
                }
            }
            Ok(())
        })
    }
}
