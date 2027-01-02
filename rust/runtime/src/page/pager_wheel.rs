use super::{Page, Surface};
use crate::{
    access::AccessHost,
    controls::batch::{PagerAction, PagerStep},
    identity::InstanceId,
    layout::{page::TextHost, tree::bit},
    session::{Event, Input},
    values::Result,
};

const ON_CHANGE: u16 = 36;
const BINDING: u16 = 37;
const ON_PAGE: u16 = 194;

pub(super) struct HostedDrag {
    pager: InstanceId,
    due: f64,
    motion: crate::controls::paging::Paging,
}

impl<'doc> Page<'doc> {
    pub fn holds_hosted_pager(&self, id: InstanceId) -> bool {
        self.hosted_pagers.iter().any(|drag| drag.pager == id)
    }

    pub fn hosted_pager_deadline(&self) -> Option<f64> {
        self.hosted_pagers.iter().map(|drag| drag.due).reduce(f64::min)
    }

    pub fn turn_hosted_pagers(&mut self, steps: &[(InstanceId, f64)], timeout: f64, surface: Surface,
        host: &mut (impl TextHost + AccessHost)) -> Result<bool> {
        self.session.step(&[])?;
        crate::session::Session::project_with(self, |p| &mut p.session, |page| {
            page.follow_session(surface, host)?;
            let mut changed = false;
            for &(pager, x) in steps {
                let Some(e) = page.layout.live(pager) else { continue };
                let tree = &mut page.layout.layout.tree;
                if !tree.is_pager(e) || !tree.n(e).has(bit::LAID) { continue }
                let width = tree.page_width(e);
                if !(width > 0.) { continue }
                let selected = tree.selected_page(e) as i64;
                let offset = tree.pager_offset_showing(e, x).clamp(-width, width);
                let previous = tree.own_scroll(e).pager_offset;
                let index = page.hosted_pagers.iter().position(|drag| drag.pager == pager).unwrap_or_else(|| {
                    page.hosted_pagers.push(HostedDrag { pager, due: surface.now, motion: Default::default() });
                    page.hosted_pagers.len() - 1
                });
                let drag = &mut page.hosted_pagers[index];
                drag.due = surface.now + timeout;
                let neighbor = drag.motion.record_offset(surface.now, selected, previous, offset);
                page.slides.stop(pager);
                tree.own_scroll(e).reveal_from = f64::NAN;
                tree.place_pager(e, offset, width);
                let position = tree.pager_position(e, width);
                if let Some(instance) = page.layout.mounted_instance(pager) { page.keep_page(instance, neighbor as i32); }
                page.fire_page(pager, position, false)?;
                changed = true;
            }
            if changed {
                page.layout.redraw();
                page.present(surface, host, false)?;
            }
            Ok(changed)
        })
    }

    pub(super) fn finish_hosted_pagers(&mut self, cancelled: Option<bool>, surface: Surface,
        host: &mut (impl TextHost + AccessHost)) -> Result<()> {
        crate::session::Session::project_with(self, |p| &mut p.session, |page| {
            let mut at = 0;
            while at < page.hosted_pagers.len() {
                if cancelled.is_none() && page.hosted_pagers[at].due > surface.now { at += 1; continue }
                let mut drag = page.hosted_pagers.remove(at);
                let Some(instance) = page.layout.mounted_instance(drag.pager) else { continue };
                page.sync_controls()?;
                let disabled = page.interaction.as_ref().and_then(|i| i.view.targets().get(instance as usize))
                    .is_none_or(|target| target.control.disabled);
                let Some(e) = page.layout.live(drag.pager) else { continue };
                let tree = &mut page.layout.layout.tree;
                if !tree.is_pager(e) { continue }
                let selected = tree.selected_page(e) as i64;
                let count = tree.laid(e).len() as i64;
                let width = tree.page_width(e);
                let offset = tree.own_scroll(e).pager_offset;
                let target = if cancelled == Some(true) { selected } else {
                    drag.motion.release_target(selected, count, disabled, offset, width, drag.motion.velocity(surface.now))
                };
                let rest = tree.pager_scroll(e, selected as usize, 0., width);
                let state = tree.own_scroll(e);
                state.reveal_from = state.offset.x;
                state.pager_offset = 0.;
                state.offset.x = rest;
                if cancelled == Some(true) { state.pager_keep = -1; }
                if selected != target { page.write_pager_selection(drag.pager, target)?; }
                page.layout.redraw();
                page.present(surface, host, false)?;
                if let Some(e) = page.layout.live(drag.pager) {
                    let selected = page.layout.layout.tree.selected_page(e);
                    if page.fire_page(drag.pager, selected as f64, true)? { page.present(surface, host, false)?; }
                }
            }
            Ok(())
        })
    }
    fn pager_instance(&self, pager: InstanceId) -> Option<u32> {
        self.session
            .instances()
            .iter()
            .position(|item| item.identity == pager)
            .map(|index| index as u32)
    }

    pub(super) fn fire_page(&mut self, pager: InstanceId, position: f64, animated: bool) -> Result<bool> {
        let Some(instance) = self.pager_instance(pager) else {
            return Ok(false);
        };
        let has_on_page = self
            .session
            .instances()
            .get(instance as usize)
            .and_then(|item| item.properties.slice(self.session.properties()))
            .is_some_and(|props| props.iter().any(|p| p.key == ON_PAGE && p.action.is_some()));
        if !has_on_page {
            return Ok(false);
        }
        let before = self.session.revision();
        let args = [Input::Double(position), Input::Bool(animated)];
        self.session.step(&[Event::ActivateWith {
            instance,
            property: ON_PAGE,
            arguments: &args,
        }])?;
        Ok(self.session.revision() != before)
    }

    fn write_pager_selection(&mut self, pager: InstanceId, target: i64) -> Result<bool> {
        let Some(instance) = self.pager_instance(pager) else {
            return Ok(false);
        };
        let Some(props) = self
            .session
            .instances()
            .get(instance as usize)
            .and_then(|item| item.properties.slice(self.session.properties()))
        else {
            return Ok(false);
        };
        let binding = props
            .iter()
            .find(|p| p.key == BINDING)
            .and_then(|p| p.binding);
        let has_change = props
            .iter()
            .any(|p| p.key == ON_CHANGE && p.action.is_some());
        let args = [Input::Int(target)];
        let mut events = Vec::with_capacity(2);
        if let Some(slot) = binding {
            events.push(Event::Set(slot, Input::Int(target)));
            if has_change {
                events.push(Event::ActivateWith {
                    instance,
                    property: ON_CHANGE,
                    arguments: &args,
                });
            }
        } else if has_change {
            events.push(if self.session.trust() == crate::model::Trust::App {
                Event::UserActivation { instance, property: ON_CHANGE, arguments: &args }
            } else {
                Event::ActivateWith { instance, property: ON_CHANGE, arguments: &args }
            });
        } else {
            return Ok(false);
        }
        self.session.step(&events)?;
        Ok(true)
    }

    fn end_pager_glide(&mut self, pager: InstanceId, e: u32) -> Option<f64> {
        if !self.slides.is_moving(pager) {
            return None;
        }
        self.slides.stop(pager);
        Some(self.layout.layout.tree.offset(e).x)
    }

    fn catch_pager(&mut self, e: u32, x: f64) {
        let tree = &mut self.layout.layout.tree;
        let offset = tree.pager_offset_showing(e, x);
        let state = tree.own_scroll(e);
        state.pager_offset = offset;
        state.offset.x = x;
        state.reveal_from = f64::NAN;
    }

    fn track_pager(
        &mut self,
        pager: InstanceId,
        delta: f64,
        surface: Surface,
        host: &mut (impl TextHost + AccessHost),
    ) -> Result<bool> {
        let Some(e) = self.layout.live(pager) else {
            return Ok(false);
        };
        let tree = &mut self.layout.layout.tree;
        let width = tree.page_width(e);
        if !(width > 0.) {
            return Ok(false);
        }
        let selected = tree.selected_page(e);
        let pages = tree.laid(e);
        let count = pages.len();
        if count == 0 {
            return Ok(false);
        }
        let current = tree.scroll(e).map_or(0., |s| s.pager_offset);
        let offset =
            crate::controls::paging::offset(current, delta, selected as i64, count as i64, width);
        if let Some(neighbor) = crate::controls::paging::neighbor(selected as i64, offset)
            .and_then(|n| usize::try_from(n).ok())
            .filter(|&n| n < count)
        {
            let page = tree.id(pages, neighbor);
            let was_kept = tree.own_scroll(e).pager_keep;
            let was_rendered =
                (neighbor == selected || was_kept == neighbor as i32) && !tree.page_awaits_layout(page);
            if was_kept != neighbor as i32 {
                tree.own_scroll(e).pager_keep = neighbor as i32;
                if tree.n(page).has(bit::DEFERRED) {
                    tree.invalidate(page);
                }
                if tree.page_awaits_layout(page) {
                    tree.invalidate(e);
                    self.layout.invalidate_layout();
                    self.session.show(&mut self.layout, host, surface.viewport)?;
                    if let Some(e) = self.layout.live(pager) {
                        let tree = &mut self.layout.layout.tree;
                        if tree.selected_page(e) == selected && tree.laid(e).len() == count {
                            tree.own_scroll(e).pager_offset = offset;
                        }
                    }
                    self.layout.redraw();
                    return Ok(true);
                }
            }
            if !was_rendered {
                self.layout.layout.tree.own_scroll(e).pager_offset = offset;
                self.layout.redraw();
                return Ok(true);
            }
        }
        let tree = &mut self.layout.layout.tree;
        tree.place_pager(e, offset, width);
        let position = tree.pager_position(e, width);
        self.layout.redraw();
        self.fire_page(pager, position, false)?;
        Ok(true)
    }

    fn settle_pager(
        &mut self,
        pager: InstanceId,
        target: i64,
        surface: Surface,
        host: &mut (impl TextHost + AccessHost),
    ) -> Result<bool> {
        let Some(e) = self.layout.live(pager) else {
            return Ok(false);
        };
        let tree = &mut self.layout.layout.tree;
        let selected = tree.selected_page(e) as i64;
        let from = tree.offset(e).x;
        let state = tree.own_scroll(e);
        state.pager_offset = 0.;
        state.reveal_from = from;
        if target != selected {
            self.write_pager_selection(pager, target)?;
            self.fire_page(pager, target as f64, true)?;
            let captured = self
                .interaction
                .as_ref()
                .map(|state| state.controls.capture(&mut self.session));
            self.present_with_field(surface, host, false, None, captured)?;
            let Some(e) = self.layout.live(pager) else {
                return Ok(false);
            };
            let now_selected = self.layout.layout.tree.selected_page(e) as i64;
            if now_selected == target {
                return Ok(false);
            }
            self.fire_page(pager, now_selected as f64, true)?;
        } else {
            self.fire_page(pager, selected as f64, true)?;
        }
        let Some(e) = self.layout.live(pager) else {
            return Ok(true);
        };
        let tree = &mut self.layout.layout.tree;
        let rest = tree.pager_rest(e);
        if rest == from {
            tree.own_scroll(e).reveal_from = f64::NAN;
            let still_paging = self.interaction.as_ref().is_some_and(|s| {
                s.controls.paging.is_paging() && s.controls.paging_pager == Some(pager)
            });
            if !still_paging && tree.own_scroll(e).pager_keep >= 0 {
                tree.own_scroll(e).pager_keep = -1;
                self.layout.redraw();
            }
            return Ok(true);
        }
        let state = tree.own_scroll(e);
        state.reveal_from = from;
        state.offset.x = rest;
        self.layout.redraw();
        Ok(true)
    }

    pub(super) fn apply_pager_step(
        &mut self,
        step: PagerStep,
        surface: Surface,
        host: &mut (impl TextHost + AccessHost),
    ) -> Result<bool> {
        let Some(e) = self.layout.live(step.pager) else {
            return Ok(false);
        };
        match step.action {
            PagerAction::Begin(delta) => {
                let selected = self.layout.layout.tree.selected_page(e) as i64;
                if let Some(state) = &mut self.interaction {
                    state.controls.paging.selected_at_start = Some(selected);
                }
                if let Some(x) = self.end_pager_glide(step.pager, e) {
                    self.catch_pager(e, x);
                }
                self.track_pager(step.pager, delta, surface, host)
            }
            PagerAction::Track(delta) => self.track_pager(step.pager, delta, surface, host),
            PagerAction::Cancel => {
                let selected = self.layout.layout.tree.selected_page(e) as i64;
                if let Some(state) = &mut self.interaction {
                    state.controls.paging.selected_at_start = None;
                }
                self.settle_pager(step.pager, selected, surface, host)
            }
            PagerAction::Release(velocity) => {
                let tree = &mut self.layout.layout.tree;
                let selected = tree.selected_page(e) as i64;
                let count = tree.laid(e).len() as i64;
                let width = tree.page_width(e);
                let offset = tree.scroll(e).map_or(0., |s| s.pager_offset);
                let disabled = self
                    .pager_instance(step.pager)
                    .and_then(|i| {
                        self.interaction
                            .as_ref()?
                            .view
                            .targets()
                            .get(i as usize)
                            .map(|t| t.control.disabled)
                    })
                    .unwrap_or(false);
                let target = self.interaction.as_mut().map_or(selected, |s| {
                    s.controls
                        .paging
                        .release_target(selected, count, disabled, offset, width, velocity)
                });
                self.settle_pager(step.pager, target, surface, host)
            }
            PagerAction::End => {
                let turning = self
                    .layout
                    .layout
                    .tree
                    .scroll(e)
                    .is_some_and(|s| s.pager_offset != 0. || s.pager_keep >= 0);
                if !turning {
                    return Ok(false);
                }
                self.slides.stop(step.pager);
                if let Some(instance) = self.pager_instance(step.pager) {
                    self.rest_pager(instance);
                }
                Ok(true)
            }
        }
    }
}
