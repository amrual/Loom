use super::{Page, Surface};
use crate::{
    host::Effect,
    model::Value,
    access::AccessHost,
    controls::{
        actions::Tap,
        batch::{Change, Input, TimedInput},
        characters::AsciiCharacters,
        focus::field_id,
        input_keys::{System, documented_key, field_key_code, modifier_names, shortcut, shortcut_keys},
        keyboard::{COMMAND, CONTROL, KeyResult, OPTION, REPEAT, SHIFT, focused_key},
        widgets::Kind as ControlKind,
    },
    identity::InstanceId,
    layout::{page::TextHost, tree::Kind},
    session::{Input as Argument, Session},
    values::{Error, Result},
};

fn modifier_args(flags: u32) -> ([Argument<'static>; 4], usize) {
    let mut args = [Argument::Null; 4];
    let mut count = 0;
    for name in modifier_names(flags) {
        args[count] = Argument::Text(name);
        count += 1;
    }
    (args, count)
}

impl Page<'_> {
    pub fn routes_keys(&self) -> bool {
        self.routes_keys
    }

    pub fn set_host_asked_document(&mut self, asked: bool) {
        self.host_asked_document = asked;
    }

    pub fn set_routes_keys(&mut self, enabled: bool) {
        self.routes_keys = enabled;
    }

    pub fn routes_shortcut_keys(&self) -> bool {
        self.routes_shortcut_keys
    }

    pub fn set_routes_shortcut_keys(&mut self, enabled: bool) {
        self.routes_shortcut_keys = enabled;
    }

    pub fn set_heeds_focus_calls(&mut self, heeds: bool) {
        self.heeds_focus_calls = heeds;
    }

    pub fn field_key_target(&self) -> Option<&str> {
        if !self.session.has_handler("fieldKey") {
            return None;
        }
        field_id(&self.session, self.focused_document_field()?).ok()?
    }

    fn asks_for_focus(&self, field: u32) -> bool {
        let current = field_id(&self.session, field).ok().flatten();
        self.session.effects().iter().any(|effect| match (self.session.effect_function_name(effect), effect) {
            (Some("ui.focus"), Effect::Action { args, .. }) => {
                let values = self.session.values();
                let wanted = args.first().and_then(|&value| match value {
                    Value::String(id) => values.string(id).ok(),
                    _ => None,
                });
                wanted != current
            }
            _ => false,
        })
    }

    pub fn is_editing(&self) -> bool {
        self.focus().is_some_and(|at| {
            self.session
                .instances()
                .get(at as usize)
                .is_some_and(|node| {
                    matches!(
                        Kind::from_code(node.kind),
                        Some(
                            Kind::TextField
                                | Kind::SearchField
                                | Kind::TokenField
                                | Kind::TimePicker
                                | Kind::CodeField
                                | Kind::KeyEntry
                        )
                    )
                })
        })
    }

    pub fn keeps_shortcuts(&self) -> bool {
        self.has_marked_text()
            || self
                .interaction
                .as_ref()
                .is_some_and(|state| state.edit_menus.shown()[0].is_some())
    }

    fn handles_document(&self, name: &str) -> bool {
        (self.routes_keys || name != "key") && self.session.has_handler(name)
    }

    fn focused_document_field(&self) -> Option<u32> {
        let state = self.interaction.as_ref()?;
        let at = state.controls.focus?;
        let target = state.view.targets().get(at as usize)?;
        if target.control.kind != ControlKind::Field || target.control.disabled {
            return None;
        }
        let node = self.session.instances().get(at as usize)?;
        matches!(
            Kind::from_code(node.kind),
            Some(Kind::TextField | Kind::SearchField | Kind::KeyEntry)
        )
        .then_some(at)
    }

    fn document_id(&self, instance: u32, handler: &str) -> Result<Option<String>> {
        if !self.handles_document(handler) {
            return Ok(None);
        }
        let node = self
            .session
            .instances()
            .get(instance as usize)
            .ok_or(Error::InvalidReference)?;
        let eligible = matches!(
            Kind::from_code(node.kind),
            Some(Kind::TextField | Kind::SearchField)
        ) || handler == "fieldKey" && node.kind == Kind::KeyEntry as u8;
        if !eligible {
            return Ok(None);
        }
        Ok(field_id(&self.session, instance)?.map(str::to_owned))
    }

    pub fn dismiss_tooltips(&mut self) {
        if let Some(tips) = self.interaction.as_mut().and_then(|state| state.controls.tips.as_mut()) {
            tips.dismiss();
        }
    }

    fn offer_document_handler(
        &mut self,
        name: &str,
        arguments: &[Argument<'_>],
        direct: bool,
        surface: Surface,
        host: &mut (impl TextHost + AccessHost),
    ) -> Result<bool> {
        if !self.handles_document(name) {
            return Ok(false);
        }
        let captured = self
            .interaction
            .as_ref()
            .map(|state| state.controls.capture(&mut self.session));
        let before = self.session.revision();
        let taken = self.session.offer_handler(name, arguments, direct)?;
        if before != self.session.revision() {
            self.present_with_field(surface, host, false, None, captured)?;
            self.leave_unseen_focus(host)?;
            self.sync_controls()?;
        }
        Ok(taken)
    }

    fn offers_key(
        &mut self,
        name: &str,
        field: Option<u32>,
        send: bool,
        flags: u32,
        surface: Surface,
        host: &mut (impl TextHost + AccessHost),
    ) -> Result<bool> {
        let system = self.interaction.as_ref().and_then(|state| state.typing_system);
        let stands_for_control = flags & CONTROL != 0 && system.is_some_and(|system| system != System::Mac);
        let (mods, count) = modifier_args(if stands_for_control { flags & !COMMAND } else { flags });
        let mods = &mods[..count];
        let repeated = flags & REPEAT != 0;
        let direct = !repeated;
        if let Some(instance) = field
            && let Some(id) = self.document_id(instance, "fieldKey")?
        {
            let args = [
                Argument::Text(name),
                Argument::Text(&id),
                Argument::Bool(send),
                Argument::List(mods),
            ];
            if self.offer_document_handler("fieldKey", &args, direct, surface, host)? {
                return Ok(true);
            }
        }
        if self.handles_document("key") {
            let args = [
                Argument::Text(name),
                Argument::List(mods),
                Argument::Bool(repeated),
            ];
            return self.offer_document_handler("key", &args, direct, surface, host);
        }
        Ok(false)
    }

    fn keeps_key(&mut self, code: u16, identity: InstanceId, flags: u32, marked: bool) -> bool {
        let Some(state) = &mut self.interaction else {
            return marked;
        };
        if marked {
            if let Some(entry) = state.marked_keys.iter_mut().find(|(k, _)| *k == code) {
                entry.1 = identity;
            } else {
                state.marked_keys.push((code, identity));
            }
            return true;
        }
        if flags & REPEAT == 0 {
            state.marked_keys.retain(|(k, _)| *k != code);
            return false;
        }
        state
            .marked_keys
            .iter()
            .any(|&(k, owner)| k == code && owner == identity)
    }

    fn settle_field(&mut self, original: InstanceId) -> Result<bool> {
        self.sync_controls()?;
        let Some(state) = self.interaction.as_ref() else {
            return Ok(false);
        };
        let Some(at) = state.controls.focus else {
            return Ok(false);
        };
        let Some(node) = self.session.instances().get(at as usize) else {
            return Ok(false);
        };
        if node.identity != original {
            return Ok(false);
        }
        let Some(target) = state.view.targets().get(at as usize) else {
            return Ok(false);
        };
        Ok(target.control.kind == ControlKind::Field
            && !target.control.disabled
            && !self.layout.closes_field(&state.view, at))
    }

    pub(super) fn takes_shortcut_inner(
        &mut self,
        name: &str,
        flags: u32,
        surface: Surface,
        host: &mut (impl TextHost + AccessHost),
    ) -> Result<bool> {
        if !self.routes_shortcut_keys
            || flags & (CONTROL | OPTION | COMMAND) != CONTROL
            || self.keeps_shortcuts()
        {
            return Ok(false);
        }
        let Some(lower) =
            shortcut(&AsciiCharacters, 0, Some(name), CONTROL).map_err(|_| Error::InvalidReference)?
        else {
            return Ok(false);
        };
        if self.is_editing() && matches!(lower.as_ref(), "a" | "c" | "x" | "z") {
            return Ok(false);
        }
        for candidate in shortcut_keys(lower.as_ref(), flags) {
            let field = self.focused_document_field();
            if self.offers_key(candidate, field, false, flags, surface, host)? {
                self.dismiss_tooltips();
                return Ok(true);
            }
        }
        Ok(false)
    }

    pub fn takes_shortcut(
        &mut self,
        name: &str,
        flags: u32,
        surface: Surface,
        host: &mut (impl TextHost + AccessHost),
    ) -> Result<bool> {
        self.session.step(&[])?;
        Session::project_with(
            self,
            |page| &mut page.session,
            |page| {
                page.catch_up(surface, host)?;
                page.sync_controls()?;
                page.takes_shortcut_inner(name, flags, surface, host)
            },
        )
    }

    fn operate_focused_control(
        &mut self,
        name: &str,
        flags: u32,
        surface: Surface,
        host: &mut (impl TextHost + AccessHost),
    ) -> Result<bool> {
        let Some(state) = self.interaction.as_ref() else {
            return Ok(false);
        };
        let Some(at) = state.controls.focus else {
            return Ok(false);
        };
        let Some(target) = state.view.targets().get(at as usize) else {
            return Ok(false);
        };
        if target.control.kind == ControlKind::Field {
            return Ok(false);
        }
        let key = documented_key(name).unwrap_or(name);
        if focused_key(key, target.control) == KeyResult::Pass {
            return Ok(false);
        }
        let mut inputs = Vec::with_capacity(3);
        if flags & SHIFT != 0 {
            inputs.push(TimedInput {
                time: surface.now,
                event: Input::HoldShift,
            });
        }
        if flags & REPEAT != 0 {
            inputs.push(TimedInput {
                time: surface.now,
                event: Input::RepeatsKey,
            });
        }
        inputs.push(TimedInput {
            time: surface.now,
            event: Input::Key(key),
        });
        let previous = self.routes_keys;
        self.routes_keys = false;
        let result = self.control(&inputs, surface, host, |_, _, _| Tap::default());
        self.routes_keys = previous;
        result?;
        Ok(true)
    }

    pub fn takes_key(
        &mut self,
        name: &str,
        flags: u32,
        surface: Surface,
        host: &mut (impl TextHost + AccessHost),
    ) -> Result<bool> {
        self.session.step(&[])?;
        Session::project_with(
            self,
            |page| &mut page.session,
            |page| {
                page.catch_up(surface, host)?;
                page.sync_controls()?;
                if name == "escape" {
                    if page.cancel_escape_step(surface, host)?
                        || page.operate_focused_control("escape", flags, surface, host)?
                    {
                        return Ok(true);
                    }
                } else if page.operate_focused_control(name, flags, surface, host)? {
                    return Ok(true);
                }
                let key_name = if name == "tab" && page.session.has_function("ui.pass") {
                    "tab"
                } else if let Some(documented) = documented_key(name) {
                    documented
                } else {
                    return Ok(false);
                };
                page.dismiss_tooltips();
                if !page.handles_document("key") {
                    return Ok(false);
                }
                let (mods, count) = modifier_args(flags);
                let repeated = flags & REPEAT != 0;
                let args = [
                    Argument::Text(key_name),
                    Argument::List(&mods[..count]),
                    Argument::Bool(repeated),
                ];
                page.offer_document_handler("key", &args, !repeated, surface, host)
            },
        )
    }

    pub(super) fn document_takes_shortcut(
        &mut self,
        letter: Option<&str>,
        flags: u32,
        surface: Surface,
        host: &mut (impl TextHost + AccessHost),
    ) -> Result<bool> {
        let Some(name) = letter else {
            return Ok(false);
        };
        self.takes_shortcut_inner(name, flags, surface, host)
    }

    pub(super) fn document_takes_field_key(
        &mut self,
        code: u16,
        flags: u32,
        surface: Surface,
        host: &mut (impl TextHost + AccessHost),
    ) -> Result<bool> {
        let Some(instance) = self.focused_document_field() else {
            return Ok(false);
        };
        let original = self.session.instances()[instance as usize].identity;
        let marked = self.has_marked_text();
        if self.keeps_key(code, original, flags, marked) {
            return Ok(false);
        }
        let Some(key_name) = field_key_code(code) else {
            return Ok(false);
        };
        if self.document_id(instance, "fieldKey")?.is_none() {
            return Ok(false);
        }
        let node = &self.session.instances()[instance as usize];
        let props = node.properties.slice(self.session.properties()).ok_or(Error::InvalidReference)?;
        let secret = crate::access::has_secret_name(&self.session, instance)?
            || super::typing_lines(&self.session, node.kind, props).1;
        let send = key_name == "return"
            && super::sends_with_command(self.session.values(), props).filter(|_| !secret).map_or_else(
                || flags & (SHIFT | OPTION) == 0 || flags & COMMAND != 0,
                |command| crate::controls::typing::submits_with(command, flags),
            );
        if self.offers_key(key_name, Some(instance), send, flags, surface, host)? {
            self.dismiss_tooltips();
            return Ok(true);
        }
        Ok(!self.settle_field(original)? || self.heeds_focus_calls && self.asks_for_focus(instance))
    }

    pub(super) fn document_takes_paste(
        &mut self,
        text: &str,
        surface: Surface,
        host: &mut (impl TextHost + AccessHost),
    ) -> Result<bool> {
        let Some(instance) = self.focused_document_field() else {
            return Ok(false);
        };
        let Some(id) = self.document_id(instance, "paste")? else {
            return Ok(false);
        };
        let original = self.session.instances()[instance as usize].identity;
        let secret = crate::access::is_secret(&self.session, instance)?;
        let offered = if secret { "" } else { text };
        let args = [Argument::Text(&id), Argument::Text(offered)];
        if self.offer_document_handler("paste", &args, false, surface, host)? {
            self.dismiss_tooltips();
            return Ok(true);
        }
        Ok(!self.settle_field(original)? || self.heeds_focus_calls && self.asks_for_focus(instance))
    }

    pub(super) fn take_traverse_key(
        &mut self,
        inputs: &[TimedInput<'_>],
        surface: Surface,
        host: &mut (impl TextHost + AccessHost),
    ) -> Result<bool> {
        let (forward, repeated) = match inputs {
            [TimedInput { event: Input::Traverse { forward }, .. }] => (*forward, false),
            [
                TimedInput { event: Input::RepeatsKey, .. },
                TimedInput { event: Input::Traverse { forward }, .. },
            ] => (*forward, true),
            _ => return Ok(false),
        };
        if self.is_editing()
            || !self.routes_keys
            || !self.session.has_function("ui.pass")
            || !self.session.has_handler("key")
        {
            return Ok(false);
        }
        let flags = if forward { 0 } else { SHIFT } | if repeated { REPEAT } else { 0 };
        let (mods, count) = modifier_args(flags);
        let args = [
            Argument::Text("tab"),
            Argument::List(&mods[..count]),
            Argument::Bool(repeated),
        ];
        let taken = self.offer_document_handler("key", &args, !repeated, surface, host)?;
        if taken {
            self.dismiss_tooltips();
            if let Some(state) = &mut self.interaction {
                state.controls.report(vec![Change::Consumed]);
            }
        }
        Ok(taken)
    }
}
