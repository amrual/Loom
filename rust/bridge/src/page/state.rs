use super::*;
use loom_runtime::controls::haptics::Gate as HapticGate;
use loom_runtime::model::{ActionId, ExprId, Value};

fn keyed_splice<'a>(session: &Session<'_>, slot: Input<'_>, field: Input<'_>, change: &[Input<'a>], reason: &mut Reason) -> Option<Vec<ListOp<'a>>> {
    let &[Input::Int(5), after, Input::List(removing), Input::List(records)] = change else { return None };
    let values = session.values();
    let data = *session.state().get(integer::<usize>(slot)?)?;
    let rows = match (data, field) {
        (Value::List(rows), Input::Null) => rows,
        (Value::Record(_), Input::Text(name)) => match values.lookup(data, name).ok()? {
            Value::List(rows) => rows,
            Value::Null => { *reason = Reason::Absent; return None }
            _ => return None,
        },
        _ => return None,
    };
    let mut keys = HashMap::with_capacity(rows.count as usize);
    for (index, &row) in values.list(rows).ok()?.iter().enumerate() {
        let Value::String(id) = values.lookup(row, "id").ok()? else { return None };
        if keys.insert(values.string(id).ok()?, index).is_some() {
            *reason = Reason::Ambiguous;
            return None;
        }
    }
    let mut removed = Vec::with_capacity(removing.len());
    for &key in removing {
        let Some(index) = keys.remove(text(key)?) else { *reason = Reason::Stale; return None };
        removed.push(index);
    }
    let at = match after {
        Input::Null => 0,
        Input::Text(key) => {
            let Some(&index) = keys.get(key) else { *reason = Reason::Stale; return None };
            index + 1 - removed.iter().filter(|&&i| i < index).count()
        }
        _ => return None,
    };
    for &record in records {
        let Input::Record(fields) = record else { return None };
        let key = text(fields.iter().find(|(name, _)| *name == "id")?.1)?;
        if keys.insert(key, 0).is_some() { *reason = Reason::Ambiguous; return None }
    }
    removed.sort_unstable();
    let mut ops = Vec::new();
    while let Some(end) = removed.pop() {
        let mut start = end;
        while removed.last().is_some_and(|&i| i + 1 == start) { start = removed.pop()?; }
        ops.push(ListOp::Splice { at: start, count: end + 1 - start, records: &[] });
    }
    if !records.is_empty() { ops.push(ListOp::Splice { at, count: 0, records }); }
    Some(ops)
}

fn hear_media(live: &mut LivePage, now: f64, wall: Option<f64>, hosted: bool, tracing: bool) -> loom_runtime::values::Result<bool> {
    use loom_motion::MediaEvent;
    const ON_CHANGE: u16 = 36;
    let mut played = std::mem::take(&mut live.played);
    let instances = live.page.session().instances();
    played.retain_mut(|(at, id, _)| {
        if instances.get(*at as usize).is_some_and(|item| item.identity == *id) { return true; }
        let Some(index) = instances.iter().position(|item| item.identity == *id) else { return false };
        *at = index as u32;
        true
    });
    if played.is_empty() { return Ok(false); }
    let count = |n: usize| Input::Int(n as i64);
    let records: Vec<_> = played.iter().map(|&(_, _, event)| match event {
        MediaEvent::Loaded { frames } => vec![("event", Input::Text("load")), ("frames", count(frames))],
        MediaEvent::Reached { frame } => vec![("event", Input::Text("frame")), ("frame", count(frame))],
        MediaEvent::Looped { frame } => vec![("event", Input::Text("loop")), ("frame", count(frame))],
        MediaEvent::Ended { frame } => vec![("event", Input::Text("end")), ("frame", count(frame))],
        MediaEvent::Failed => vec![("event", Input::Text("failed"))],
    }).collect();
    let values: Vec<_> = records.iter().map(|record| [Input::Record(record)]).collect();
    let events = played.iter().zip(&values)
        .map(|(&(instance, _, _), arguments)| Event::ActivateWith { instance, property: ON_CHANGE, arguments })
        .collect();
    live.page.with_session(|s| {
        s.set_wall(now, wall);
        s.step_at(now, events, hosted, tracing, false)
    })?;
    Ok(true)
}

fn row_heights(hints: &[Input<'_>]) -> Option<Vec<(u32, Vec<f64>)>> {
    hints.iter().map(|&entry| {
        let &[node, Input::List(values)] = list(entry)? else { return None };
        let heights = values.iter().map(|&value| number(value).filter(|n| n.is_finite())).collect::<Option<_>>()?;
        Some((integer(node)?, heights))
    }).collect()
}

fn shared(out: &mut frame::Writer, values: Values<'_>, value: Value) -> Option<()> {
    if let Some(slot) = values.snapshot_slot(value) {
        out.byte(9)?;
        return out.u32(slot.0);
    }
    let Value::List(range) = value else { return out.value(values, value, 0) };
    let items = values.list(range).ok()?;
    if !items.iter().any(|&item| values.snapshot_row(item).is_some()) {
        return out.value(values, value, 0);
    }
    out.byte(10)?;
    out.count(items.len())?;
    let mut index = 0;
    while index < items.len() {
        let item = items[index];
        if let Some((slot, start)) = values.snapshot_row(item) {
            let mut n = 1;
            while index + n < items.len()
                && values.snapshot_row(items[index + n]) == Some((slot, start + n))
            {
                n += 1;
            }
            out.count(n)?;
            out.u32(slot.0)?;
            out.count(start)?;
            index += n;
        } else {
            out.count(0)?;
            out.value(values, item, 1)?;
            index += 1;
        }
    }
    Some(())
}

fn changed(out: &mut frame::Writer, session: &Session<'_>, slot: SlotId, known: u64) -> Option<()> {
    let revision = session.slot_revision(slot)?;
    if known == revision {
        return out.byte(0);
    }
    let values = session.values();
    let value = *session.state().get(slot.0 as usize)?;
    if let Value::List(range) = value
        && let Some(edit) = session.list_edit_since(slot, known)
    {
        let rows = values.list(range).ok()?.get(edit.start..edit.new_end)?;
        out.byte(2)?;
        out.u64(revision)?;
        out.count(edit.start)?;
        out.count(edit.old_end)?;
        out.count(rows.len())?;
        for &row in rows {
            out.value(values, row, 1)?;
        }
        return Some(());
    }
    out.byte(1)?;
    out.u64(revision)?;
    shared(out, values, value)
}

fn changed_slots(out: &mut frame::Writer, session: &Session<'_>, before: u64) -> Option<()> {
    if before == session.revision() { return out.u32(0) }
    let start = out.0.len();
    out.u32(0)?;
    let mut count = 0u32;
    for i in 0..session.state().len() {
        let slot = SlotId(i.try_into().ok()?);
        if session.slot_revision(slot)? > before {
            out.u32(slot.0)?;
            count += 1;
        }
    }
    out.0[start..start + 4].copy_from_slice(&count.to_le_bytes());
    Some(())
}

pub(super) fn outcome(live: &mut LivePage, before: u64, mut out: frame::Writer) -> Option<Vec<u8>> {
    program::hear(live);
    if !live.is_led_by_host() {
        live.page.take_scroll_effects().ok()?;
    }
    let answered = code::effects(live)?;
    let session = live.page.session();
    let (start, is_changed) = (out.0.len(), session.revision() != before);
    out.u32(session.animation_ms())?;
    out.floats(&[session.next_deadline().unwrap_or(f64::INFINITY)])?;
    changed_slots(&mut out, session, before)?;
    let at = out.0.len();
    match answered {
        Some(effects) => out.put(&effects)?,
        None => frame::effects(&mut out, session, true)?,
    }
    live.page.take_scroll_effects().ok()?;
    live.page.hold_effects(false);
    live.collect_landings();
    let landed = std::mem::take(&mut live.display_landings);
    if !landed.is_empty() {
        let count = u32::from_le_bytes(out.0[at..at + 4].try_into().ok()?) + landed.len() as u32;
        out.0[at..at + 4].copy_from_slice(&count.to_le_bytes());
        for (number, lands) in landed {
            out.byte(9)?;
            out.u64(number)?;
            out.byte(lands.into())?;
        }
    }
    if is_changed || out.0[at..at + 4] != [0; 4] {
        live.keep_outcome(&out.0[start..]);
    }
    Some(out.0)
}

fn glass_press(page: &mut Page<'_>, glass: loom_runtime::controls::page::GlassPress, external: bool) -> Option<Vec<u8>> {
    use loom_runtime::controls::page::GlassPress;
    let (tag, at) = match glass {
        GlassPress::Nobody => return Some(vec![0]),
        GlassPress::Glass(at) => (1, at),
        GlassPress::Outside(at) if external => (2, at),
        GlassPress::Outside(_) => return Some(vec![2]),
    };
    let mut frame = page.control_frame(at).or_else(|_| page.inspected_frame(at)).ok()?;
    let snapshot = page.snapshot().ok()?;
    if tag == 1 {
        let element = snapshot.layout.element(at as usize)?;
        let shifted = snapshot.layout.shifted_frame(element);
        let base = snapshot.layout.layout.tree.n(element).frame;
        frame.x += base.x - shifted.x;
        frame.y += base.y - shifted.y;
    }
    let session = snapshot.session;
    let items = session.instances();
    let item = items.get(at as usize)?;
    let mut out = frame::Writer(vec![tag]);
    out.u32(item.node.0)?;
    out.u32(crate::mac_display::name(items, at as usize))?;
    out.floats(&[frame.x, frame.y, frame.width, frame.height])?;
    if tag == 2 {
        host::append_press(session, at, &mut out.0)?;
    }
    Some(out.0)
}

fn theme(live: &mut LivePage, colors: Input<'_>, backdrop: Input<'_>) -> Option<()> {
    let Input::Record(entries) = colors else { return None };
    let (backdrop, phase) = wallpaper(backdrop)?;
    let mut env = input::appearance(live.library.environment(), entries)?;
    if let Some(scope) = live.page.session().environment_scope() {
        env = env.with_document_scope(scope.clone());
    }
    if !live.page.has_appearance(&env, &backdrop, phase) {
        live.page.defer_environment(env).ok()?;
        live.page.set_wallpaper(backdrop, phase);
    } else if live.page.session().used_host_values() {
        live.page.with_session(|session| session.refresh_environment(env)).ok()?;
    }
    if let Some(hosted) = &mut live.metrics.hosted { hosted.context = None; }
    let affected = live.page.clear_host_text_layouts();
    if !affected.is_empty() {
        live.metrics.forget_hosted_texts(live.page.session(), &affected);
    }
    Some(())
}

fn fit_surface(live: &mut LivePage, surface: &mut Surface, reason: &mut Reason) -> Option<()> {
    let size = surface.viewport;
    if size.width == f64::INFINITY || size.height == f64::INFINITY {
        let measured = live.metrics.proposal(&mut live.page, surface, size, None, reason)?;
        if size.width == f64::INFINITY { surface.viewport.width = measured.width; }
        if size.height == f64::INFINITY { surface.viewport.height = measured.height; }
    }
    Some(())
}

fn moment(time: Input<'_>) -> Option<(f64, Option<f64>)> {
    Some(match time {
        Input::List(&[now, wall]) => (number(now)?, Some(number(wall)?)),
        now => (number(now)?, None),
    })
}

fn deadline(live: &LivePage) -> Option<Vec<u8>> {
    let mut writer = frame::Writer(Vec::with_capacity(8));
    writer.floats(&[live.page.snapshot().ok()?.session.next_deadline().unwrap_or(f64::INFINITY)])?;
    Some(writer.0)
}

struct ScopeBatch {
    scope: loom_runtime::DocumentScope,
    messages: Vec<loom_runtime::ScopeMessage>,
}

fn limit_reason(error: loom_runtime::values::Error, action: bool, reason: &mut Reason) {
    if let loom_runtime::values::Error::Limit(limit) = error {
        *reason = match limit {
            "timer limit" => Reason::TimerLimit,
            "action instruction limit" => Reason::ActionLimit,
            "instruction limit" if action => Reason::ExpressionLimit,
            "value arena" => Reason::ArenaLimit,
            "state memory limit" => Reason::StateLimit,
            "element count" => Reason::ElementLimit,
            "evaluation time" => Reason::TimeLimit,
            "frame work" | "instruction limit" => Reason::FrameLimit,
            _ => *reason,
        };
    }
}

fn root_command(data: &[u8]) -> LoomBridgeAnswer {
    packet(data, |root| match list(root)? {
        [Input::Text("documentScope")] => Some(keep(|_| 0, || Some(loom_runtime::DocumentScope::new()))),
        [Input::Text("flightDeck")] => Some(flight_deck::open()),
        [Input::Text("popover")] => Some(popovers::open()),
        [Input::Text("haptics")] => Some(keep(|_| 0, || Some(std::sync::Mutex::new(HapticGate::default())))),
        [Input::Text("send"), Input::Null, Input::List([Input::Int(10)])] => {
            loom_runtime::environment::SystemFacts::forget_all();
            Some(LoomBridgeAnswer::empty(crate::DONE))
        }
        other => super::host_rules::dispatch(other).map(|out| bytes(|| Some(out))),
    }).unwrap_or_else(|| Reason::Invalid.refused())
}

fn scope_command(scope: &loom_runtime::DocumentScope, data: &[u8]) -> LoomBridgeAnswer {
    enum Action {
        TakeMessages,
        ClearJournal,
    }
    let Some(action) = packet(data, |root| match list(root)? {
        [Input::Text("takeScopeMessages")] => Some(Action::TakeMessages),
        [Input::Text("clearJournal")] => Some(Action::ClearJournal),
        _ => None,
    }) else {
        return Reason::Invalid.refused();
    };
    match action {
        Action::TakeMessages => {
            let messages = scope.take_messages();
            if messages.is_empty() {
                return LoomBridgeAnswer::empty(crate::DONE);
            }
            keep(
                |batch: &ScopeBatch| batch.messages.len(),
                || Some(ScopeBatch { scope: scope.clone(), messages }),
            )
        }
        Action::ClearJournal => {
            scope.clear();
            bytes(|| Some(vec![1]))
        }
    }
}

pub(super) fn scope_observe(scope: &loom_runtime::DocumentScope, request: Option<&[u8]>) -> LoomBridgeAnswer {
    let Some(data) = request else { return Reason::Invalid.refused() };
    let Some(()) = packet(data, |root| match list(root)? {
        [Input::Text("journalEntries")] => Some(()),
        _ => None,
    }) else {
        return Reason::Invalid.refused();
    };
    bytes(|| {
        let entries = scope.entries();
        let mut out = frame::Writer(Vec::new());
        out.count(entries.len())?;
        for entry in &entries {
            out.string(entry)?;
        }
        Some(out.0)
    })
}

pub(super) fn request(id: u64, data: &[u8]) -> LoomBridgeAnswer {
    if id == 0 {
        if let Some(answer) = super::pointer_lock::request(data) {
            return answer;
        }
        if let Some(answer) = super::press_pass::request(data) {
            return answer;
        }
        return root_command(data);
    }
    let Some(handle) = find::<PageHandle>(id) else {
        if let Some(scope) = find::<loom_runtime::DocumentScope>(id) {
            return scope_command(&scope, data);
        }
        if let Some(deck) = find::<FlightDeck>(id) {
            return deck.ask(data, flight_deck::command);
        }
        if let Some(popover) = find::<super::popovers::HeldPopover>(id) {
            return popover.ask(data);
        }
        if let Some(gate) = find::<std::sync::Mutex<HapticGate>>(id) {
            return haptics::ask(&gate, data);
        }
        return Reason::Stale.refused();
    };
    command(id, &handle, program::Asked::Packet(data))
}

pub(super) fn command(id: u64, handle: &PageHandle, asked: program::Asked<'_>) -> LoomBridgeAnswer {
    reply_handle(handle, |guard, reason| {
        let live = guard.as_mut()?;
        let mut restore_missed = false;
        let result = asked.read(|root| {
            let request = list(root)?;
            let snap = live.page.snapshot().ok()?;
            let session = snap.session;
            let before = session.revision();
            let mut verdict = None;
            let mut pointer_result = None;
            let mut flights = frame::Writer(Vec::new());
            let mut layers = frame::Writer(Vec::new());
            let mut prefix = frame::Writer(Vec::new());
            let mut revision_result = None;
            let mut placement = None;
            let mut positions = None;
            let mut moved_rows = None;
            let mut record = None;
            match *request {
                [Input::Text("present"), generation, revision, Input::Bool(success)] => {
                    let generation = integer::<u64>(generation)?;
                    let revision = integer(revision)?;
                    *reason = Reason::Stale;
                    if generation != id { return None }
                    live.present(revision, success)?;
                    return Some(live.stamp(id, revision).0);
                }
                [Input::Text(mode @ ("readShared" | "listCount")), index] => {
                    let value = *session.state().get(integer::<usize>(index)?)?;
                    let mut out = frame::Writer(Vec::new());
                    if mode == "listCount" {
                        let count = match value {
                            Value::List(range) => Value::Int(i64::from(range.count)),
                            _ => Value::Null,
                        };
                        out.value(session.values(), count, 0)?;
                    } else {
                        shared(&mut out, session.values(), value)?;
                    }
                    return Some(out.0);
                }
                [Input::Text("stateChanges"), Input::Text(mode @ ("reload" | "reopen"))] => {
                    let hidden = (mode == "reload").then(|| super::document::node_facts::secrets(session.document()));
                    let mut out = frame::Writer(Vec::new());
                    out.u32(0)?;
                    for index in 0..session.state().len() {
                        if hidden.as_ref().is_some_and(|secret| secret[index]) { continue }
                        let slot = SlotId(index.try_into().ok()?);
                        if live.supplied_slots.get(index) == Some(&true) || session.slot_revision(slot)? > 1 {
                            out.u32(slot.0)?;
                        }
                    }
                    let count = u32::try_from(out.0.len() / 4 - 1).ok()?;
                    out.0[..4].copy_from_slice(&count.to_le_bytes());
                    for at in (4..out.0.len()).step_by(4) {
                        let index = u32::from_le_bytes(out.0[at..at + 4].try_into().ok()?);
                        let start = out.0.len();
                        if out.value(session.values(), session.state()[index as usize], 0).is_none() {
                            out.0.truncate(start);
                            break;
                        }
                    }
                    return Some(out.0);
                }
                [Input::Text("stateChanges"), cursor] => {
                    let since = match cursor {
                        Input::Null => before,
                        Input::List([generation, revision]) => {
                            let revision = integer(*revision)?;
                            if integer::<u64>(*generation)? != id || revision > before {
                                *reason = Reason::Stale;
                                return None;
                            }
                            revision
                        }
                        _ => return None,
                    };
                    let mut out = frame::Writer(Vec::with_capacity(20));
                    out.u64(id)?;
                    out.u64(before)?;
                    changed_slots(&mut out, session, since)?;
                    return Some(out.0);
                }
                [Input::Text("changed"), index, Input::List(known)] => {
                    let mut out = frame::Writer(Vec::new());
                    for (slot, &known) in (integer(index)?..).zip(known.iter()) {
                        changed(&mut out, session, SlotId(slot), integer(known)?)?;
                    }
                    return Some(out.0);
                }
                [Input::Text("rowItems"), node] => {
                    let mut out = frame::Writer(Vec::new());
                    out.value(session.values(), session.lazy_items(integer(node)?).unwrap_or(Value::Null), 0)?;
                    return Some(out.0);
                }
                [Input::Text("read"), index] => {
                    let mut out = frame::Writer(Vec::new());
                    if matches!(index, Input::Null) {
                        out.count(session.state().len())?;
                        for &value in session.state() {
                            out.value(session.values(), value, 0)?;
                        }
                    } else {
                        out.value(
                            session.values(),
                            *session.state().get(integer::<usize>(index)?)?,
                            0,
                        )?;
                    }
                    return Some(out.0);
                }
                [Input::Text(mode @ ("eval" | "evalShared")), index, args] => {
                    let expression = ExprId(integer(index)?);
                    let args = list(args)?;
                    let state = if mode == "evalShared" { session.state().to_vec() } else { Vec::new() };
                    return live
                        .page
                        .with_session(|s| {
                            s.evaluate(expression, args, |values, value| {
                                let mut out = frame::Writer(Vec::new());
                                if mode == "evalShared" {
                                    if let Some(slot) = values.snapshot_slot(value) {
                                        out.0.push(9);
                                        out.0.extend_from_slice(&slot.0.to_le_bytes());
                                        return Ok(Some(out.0));
                                    }
                                    let is_list = matches!(value, Value::List(_));
                                    if let Some(slot) = state.iter().position(|&kept| is_list && kept == value) {
                                        return Ok(out.byte(11).and_then(|()| out.count(slot)).map(|()| out.0));
                                    }
                                }
                                Ok(out.value(values, value, 0).map(|()| out.0))
                            })
                        })
                        .ok()?;
                }
                [Input::Text("holdRow"), owner, ref position @ ..] => {
                    let (key, offset, once) = match *position {
                        [key, offset, Input::Bool(once)] => (Some(key), number(offset)?, once),
                        [] => (None, 0., false),
                        _ => return None,
                    };
                    let scroll = match owner {
                        Input::Int(at) => Some(u32::try_from(at).ok()?),
                        Input::Null => if key.is_some() { Some(live.page.scroll_instance(None)?) } else { None },
                        _ => Some(queries::row_scope(&snap, id, owner, reason)??),
                    };
                    if let Some(at) = scroll {
                        *reason = Reason::Stale;
                        let e = snap.layout.element(at as usize)?;
                        let tree = &snap.layout.layout.tree;
                        if !tree.is_live(e) || tree.n(e).kind != loom_runtime::layout::tree::Kind::Scroll { return None }
                    }
                    live.page.hold_row(scroll, key, offset, once).ok()?;
                    return Some(vec![1]);
                }
                [Input::Text("stepTime"), Input::Int(id), Input::Int(field), Input::Bool(up)] => {
                    let id = loom_runtime::identity::InstanceId(id as u64);
                    let field = usize::try_from(field).unwrap_or(usize::MAX);
                    verdict = Some(live.page.step_time(id, field, up, live.surface, &mut live.metrics).ok()?);
                }
                [Input::Text("writeField"), Input::List(&[Input::Int(generation), Input::Int(field)]), Input::Text(text)] => {
                    *reason = Reason::Stale;
                    if generation as u64 != id || !live.page.write_host_field(loom_runtime::identity::InstanceId(field as u64), text, live.surface, &mut live.metrics).ok()? {
                        return None;
                    }
                }
                [Input::Text("focusKey"), Input::Int(identity), Input::Text(key), Input::Bool(repeats)] => {
                    *reason = Reason::Stale;
                    super::interaction::focus_key(live, identity, key, repeats)?;
                }
                [Input::Text("turnPagers"), now, timeout, Input::List(chain)] => {
                    let surface = Surface { now: number(now).filter(|t| t.is_finite())?, ..live.surface };
                    let timeout = number(timeout).filter(|t| t.is_finite() && *t >= 0.)?;
                    let steps = chain.iter().map(|&step| {
                        let &[Input::Int(id), x] = list(step)? else { return None };
                        Some((loom_runtime::identity::InstanceId(id as u64), number(x).filter(|x| x.is_finite())?))
                    }).collect::<Option<Vec<_>>>()?;
                    verdict = Some(live.page.turn_hosted_pagers(&steps, timeout, surface, &mut live.metrics).ok()?);
                    live.surface = surface;
                }
                [Input::Text("rowIcons"), Input::List(icons)] => super::swipes::give_icons(live, icons)?,
                [Input::Text("stepRows"), now] => super::swipes::step_rows(live, number(now)?)?,
                [Input::Text("closeRows"), now, Input::Bool(animated), Input::Bool(drops)] => verdict = Some(super::swipes::close_rows(live, number(now)?, animated, drops)?),
                [Input::Text("look"), Input::Int(target), dx, dy, Input::Bool(locked)] => {
                    let look = loom_runtime::controls::pointer_lock::Look {
                        dx: number(dx)?,
                        dy: number(dy)?,
                        locked,
                    };
                    verdict = Some(live.page.perform_look(
                        loom_runtime::identity::InstanceId(target as u64),
                        look,
                        &mut live.metrics,
                    ).ok()?);
                }
                [Input::Text(command @ ("pointer" | "pointerWithRipples" | "pointerDown")), event, wx, wy, mods, now, Input::Bool(buttons), threshold, age, ref external @ ..] if matches!(external, [] | [Input::Bool(_)]) => 'press: {
                    use loom_runtime::controls::{Point, actions::Tap, batch::{Change, Input as Control, TimedInput}, page::PointerRoute};
                    let (parts, missed) = match list(event)? {
                        [parts @ .., Input::List(ids)] if matches!(parts, [Input::Int(0 | 29), ..]) => (parts, super::interaction::missed_layers(ids)?),
                        parts => (parts, Vec::new()),
                    };
                    if command == "pointerDown" { prefix.count(0)?; }
                    restore_missed = !missed.is_empty();
                    live.page.miss_layers(missed);
                    let (parts, sample) = match *parts {
                        [Input::Int(3), .., x, y, Input::Int(count), timestamp] if parts.len() == 14 && live.display_link =>
                            (&parts[..10], Some(([number(x)?, number(y)?], count, number(timestamp)?))),
                        _ => (parts, None),
                    };
                    let mut policy = None;
                    let mut fired = false;
                    let mut keeps_focus = false;
                    let modifiers: u32 = integer(mods)?;
                    let leaving = matches!(parts, [Input::Int(2), Input::Null, Input::Null]);
                    let mut event = match *parts {
                        [Input::Int(7), Input::Text("drag"), Input::Bool(moved)] => {
                            if live.outgoing_text.is_none() { break 'press }
                            if !moved { live.outgoing_text = None; }
                            Control::CancelPress
                        }
                        [Input::Int(1), _, _, Input::Null, Input::Bool(false)] => {
                            live.outgoing_text = None;
                            super::interaction::control(Input::List(parts))?
                        }
                        [Input::Int(2), Input::Null, Input::Null] => Control::HoverAction { point: None, slide: None },
                        [Input::Int(1), x, y, Input::Bool(reached), Input::Bool(false), Input::Int(_)] => {
                            if !reached || modifiers & loom_runtime::controls::keyboard::CONTROL != 0 {
                                Control::CancelPress
                            } else {
                                Control::Release { point: Point { x: number(x)?, y: number(y)? }, window_local: None, cancelled: false }
                            }
                        }
                        [Input::Int(12), Input::Bool(shown)] => {
                            fired = true;
                            Control::CheckHold { point: live.hold_point.take()?, window_hit: shown, shown }
                        }
                        [Input::Int(29), x, y, _] => {
                            let point = Point { x: number(x)?, y: number(y)? };
                            let revision = live.page.snapshot().ok()?.revision;
                            let surface = loom_runtime::page::Surface { now: number(now)?, ..live.surface };
                            let eligible = live.page.takes_row_press(point, surface, &mut live.metrics).ok()?;
                            let changed = live.page.snapshot().ok()?.revision != revision;
                            live.page.miss_layers(Vec::new());
                            pointer_result = Some((changed, u8::from(eligible) << 2, String::new(), None, None, None, None, None, None::<String>, None::<String>, None));
                            break 'press;
                        }
                        [Input::Int(0), _, _, _, Input::Bool(window), Input::Bool(topmost), ref kept @ ..] if matches!(kept, [] | [Input::Bool(_)]) => {
                            policy = Some((window, topmost));
                            keeps_focus = matches!(kept, [Input::Bool(true)]);
                            super::interaction::control(Input::List(&parts[..4]))?
                        }
                        [Input::Int(12), x, y, Input::Bool(shown), ref hold @ ..] if matches!(hold, [] | [Input::Bool(true)]) => {
                            if !hold.is_empty() && live.page.row_hold().is_none() { return None; }
                            fired = true;
                            Control::CheckHold { point: Point { x: number(x)?, y: number(y)? }, window_hit: shown, shown }
                        }
                        _ => super::interaction::control(Input::List(parts))?,
                    };
                    let strays = (live.display_link || live.surface.renders_frames)
                        && matches!(event, Control::DragMove { .. } | Control::DragEnd { .. })
                        && !live.page.is_right_dragged();
                    if live.page.checks_window() {
                        match &mut event {
                            Control::Release { point, window_local, cancelled: false } => *window_local = live.page.window_press_local(*point).ok()?,
                            Control::CheckHold { point, window_hit, .. } => *window_hit = live.page.window_press_local(*point).ok()?.is_some(),
                            _ => {}
                        }
                    }
                    let point = match event {
                        Control::ClickPress { point, .. } | Control::Hover { point, .. } => Some(point),
                        Control::BarPress { .. } | Control::MovePress { .. } | Control::Release { .. } | Control::CheckHold { .. } | Control::DoubleTap { .. } | Control::CancelPress | Control::HoverAction { .. } | Control::LeaveLook
                        | Control::Wheel { .. } | Control::PagerWheel { .. } | Control::ContextMenu { .. } | Control::Pinch { .. }
                        | Control::DragBegin { .. } | Control::RightDragBegin { .. } | Control::DragMove { .. } | Control::DragEnd { .. } | Control::HostBounces(_) => None,
                        _ => return None,
                    };
                    let unplaced = match event {
                        Control::ClickPress { point, .. } if live.surface.renders_frames => {
                            let shown = live.page.snapshot().ok()?;
                            !shown.layout.follows(shown.session) && live.page.declines_focus_at(point).is_err()
                        }
                        _ => false,
                    };
                    let probe = match event {
                        _ if unplaced => None,
                        Control::Release { point, cancelled: false, .. } if live.page.holding_text() => Some(point),
                        Control::ContextMenu { point, .. } => Some(point),
                        _ => point,
                    };
                    let (route, hit) = match probe {
                        Some(p) => live.pointer_target(p, matches!(event, Control::ClickPress { .. }), command == "pointer" && !live.display_link && !live.surface.renders_frames)?,
                        None => (PointerRoute::Page, None),
                    };
                    if route == PointerRoute::Platform && point.is_some() {
                        return None;
                    }
                    let glass = if let Control::ClickPress { point, .. } = event && !unplaced {
                        let (glass, opening) = live.page.press_targets(point).ok()?;
                        if command == "pointerDown" {
                            if let Some(hit) = opening {
                                super::queries::write_hit(&mut live.page, hit, &mut prefix, false)?;
                                let size = u32::try_from(prefix.0.len() - 4).ok()?;
                                prefix.0[..4].copy_from_slice(&size.to_le_bytes());
                            }
                        }
                        glass_press(&mut live.page, glass, matches!(external, [Input::Bool(true)]))
                    } else if command == "pointerDown" {
                        return None;
                    } else {
                        None
                    };
                    let mut surface = live.surface;
                    surface.now = number(now)?;
                    if fired && let Some(due) = live.page.row_hold().map(|(due, _)| due).or_else(|| live.page.hold_deadline()) {
                        surface.now = surface.now.max(due);
                    }
                    let window = Point { x: number(wx)?, y: number(wy)? };
                    let allows_focus = match event { Control::ClickPress { point, .. } => unplaced || !live.page.declines_focus_at(point).ok()?, _ => false };
                    if live.display_link && matches!(event, Control::ClickPress { .. }) {
                        live.pressed_entry = match route {
                            PointerRoute::Editor(at) if allows_focus => {
                                let item = live.page.snapshot().ok()?.session.instances().get(at as usize)?;
                                (item.kind == loom_runtime::layout::tree::Kind::KeyEntry as u8).then_some(item.identity)
                            }
                            _ => None,
                        };
                    }
                    let held_thumb = live.page.holds_scroll_thumb();
                    let revision = live.page.snapshot().ok()?.revision;
                    live.page.set_keeps_hovered(true);
                    live.page.set_looks_again(live.display_link);
                    let mut inputs = [TimedInput { time: surface.now, event }; 8];
                    let jumping = loom_runtime::controls::keyboard::OPTION | if surface.renders_frames { loom_runtime::controls::keyboard::SHIFT } else { 0 };
                    let jumps = matches!(event, Control::ClickPress { .. } | Control::BarPress { .. })
                        && modifiers & jumping != 0;
                    if let Control::HostBounces(bounces) = event { live.stays_within_ends = !bounces; }
                    let wheel;
                    let first = match event {
                        Control::HoverAction { .. } if leaving => Some(Control::LeaveLook),
                        Control::Wheel { .. } if live.stays_within_ends => Some(Control::HostBounces(false)),
                        Control::Wheel { dx, dy, phase, momentum, precise: true, .. }
                            if (phase.flags().0 | momentum.flags().0) != 0 && sample.is_some() => {
                            let (unaccelerated, scroll_count, timestamp) = sample?;
                            wheel = loom_motion::ScrollEvent {
                                accelerated: [dx, dy], unaccelerated, timestamp, scroll_count,
                                phase: loom_motion::Phase(phase.flags().0),
                                momentum_phase: loom_motion::Phase(momentum.flags().0),
                            };
                            Some(Control::HostTrackpad(&wheel))
                        }
                        Control::Wheel { phase, momentum, .. } if live.display_link => {
                            use loom_runtime::controls::wheel::Phase;
                            Some(Control::HostBounces(phase != Phase::None || momentum != Phase::None))
                        }
                        _ => super::interaction::press_handler(event),
                    };
                    let second = match event {
                        Control::CancelPress => None,
                        _ => super::interaction::second_click(&live.page, parts),
                    };
                    let scene = match event {
                        Control::DragEnd { point, .. } if !strays && !live.page.holds_scene() => {
                            live.page.scene_input(2, point).ok()?
                        }
                        _ => super::interaction::scene_input_of(&mut live.page, event)?,
                    };
                    let args = super::interaction::scene_args(&scene);
                    let handlers = super::interaction::scene_handlers(&scene, &args);
                    let drag = match event {
                        Control::ClickPress { point, .. } if route == PointerRoute::Drag => Some(Control::DragBegin { point }),
                        Control::MovePress { .. } | Control::Release { .. } if live.page.is_right_dragged() => None,
                        Control::MovePress { point, .. } => Some(Control::DragMove { point, threshold: number(threshold)?, modifiers }),
                        Control::Release { .. } if matches!(parts, [Input::Int(1), _, _, _, _, Input::Bool(true)]) => {
                            live.page.forget_drag();
                            None
                        }
                        Control::Release { point, .. } => Some(Control::DragEnd { point, threshold: number(threshold)?, modifiers }),
                        _ => None,
                    };
                    let sample_time = surface.now - number(age)?;
                    let mut start = 6;
                    let kept = keeps_focus.then_some(Control::HostPress { keeps_focus });
                    let lost = match event {
                        Control::ClickPress { .. } if surface.renders_frames => live.page.left_drag_point(),
                        _ => None,
                    };
                    let lost = match lost {
                        Some(point) => Some(Control::DragEnd { point, threshold: number(threshold)?, modifiers }),
                        None => matches!(parts, [Input::Int(7), Input::Bool(false)]).then_some(Control::ForgetScrub),
                    };
                    for event in [jumps.then_some(Control::HoldShift), drag, second, first, kept, lost].into_iter().flatten() {
                        start -= 1;
                        inputs[start] = TimedInput { time: sample_time, event };
                    }
                    let mut end = 7;
                    if surface.renders_frames && let Control::MovePress { point, .. } = event && let Some(hover) = super::interaction::hover_of_held_move(&live.page, point) {
                        inputs[end] = TimedInput { time: surface.now, event: hover };
                        end += 1;
                    }
                    let heard = if strays { &[] } else { &inputs[start..end] };
                    let releases = matches!(event, Control::Release { .. });
                    if releases { live.page.take_unhandled_link(); }
                    let selection = hit.as_ref().is_some_and(|h| h.selectable);
                    let shape = hit.as_ref().and_then(text_hit::TextHit::cursor).map(str::to_owned);
                    let menu = if matches!(event, Control::ContextMenu { .. }) { hit.as_ref().and_then(text_hit::TextHit::action) } else { None };
                    let mut has_menu = false;
                    let shown = matches!(event, Control::Wheel { .. }).then(|| super::interaction::field_room(&live.page)).flatten();
                    let turns_field = live.page.offer_field_wheel(shown);
                    let (snapshot, changes) = if let Some(action) = menu {
                        has_menu = live.page.perform_text_action(action, "menu", &mut live.metrics).ok()?;
                        (live.page.snapshot().ok()?, &[][..])
                    } else {
                        if matches!(event, Control::ClickPress { .. }) { live.prepare_selection(); }
                        live.metrics.pointer_hit = hit;
                        let result = live.page.step_inputs(&handlers, heard, surface, &mut live.metrics,
                            |_, local, _| Tap { local: local.unwrap_or_default(), window, modifiers });
                        live.metrics.pointer_hit = None;
                        result.ok()?
                    };
                    let row_took_press = surface.renders_frames && matches!(event, Control::ClickPress { .. }) && snapshot.layout.row_took_click;
                    let picked = changes.iter().find_map(|change| {
                        let Change::Pick { instance, index } = *change else { return None };
                        let item = snapshot.session.instances().get(instance as usize)?;
                        (item.kind == loom_runtime::layout::tree::Kind::Segments as u8).then_some((item.identity.0, index))
                    });
                    let uncovered = changes.iter().find_map(|change| {
                        let Change::Uncover { instance, .. } = *change else { return None };
                        let props = snapshot.session.instances().get(instance as usize)?.properties.slice(snapshot.session.properties())?;
                        Some(loom_runtime::layout::host_text::host_text_ref(props, snapshot.session.values()).map_or("", |(name, _)| name).to_owned())
                    });
                    let mut changed = !scene.is_empty()
                        || revision != snapshot.revision
                        || !changes.is_empty()
                        || live.metrics.missing
                        || snapshot.moves_on && !matches!(event, Control::Hover { .. });
                    let mut handled = match event {
                        Control::Wheel { .. } => changes.iter().any(|change| matches!(change, Change::Consumed)
                            || live.display_link && matches!(change, Change::Scroll { .. } | Change::RowSwipe(_) | Change::SwipeDrag { .. } | Change::Wheel { .. })),
                        Control::Pinch { .. } => changes.iter().any(|change| matches!(change, Change::Pinch { .. } | Change::LeavePinch { .. })),
                        Control::DragMove { .. } | Control::DragEnd { .. } => changes.iter().any(|change| matches!(change, Change::Drag { .. } | Change::LeaveDragged(_))),
                        Control::ContextMenu { .. } => has_menu || changes.iter().any(|change| matches!(change, Change::Consumed | Change::ContextMenu { .. })),
                        Control::BarPress { .. } | Control::PagerWheel { .. } | Control::RightDragBegin { .. } => changes.iter().any(|change| matches!(change, Change::Consumed)),
                        _ => row_took_press,
                    };
                    let turned = turns_field && live.page.take_field_wheel(shown, surface, &mut live.metrics).ok()?;
                    changed |= turned;
                    handled |= turned;
                    changed |= super::interaction::follow_editor_press(live, &event, surface, modifiers)?;
                    if row_took_press { live.pressed_search = None; }
                    if live.display_link {
                        if matches!(event, Control::ClickPress { .. }) || live.selection.is_some()
                            && matches!(event, Control::MovePress { .. } | Control::Release { .. } | Control::CancelPress)
                        {
                            let had_selection = live.selection.is_some();
                            if selection || had_selection {
                                live.update_selection(&inputs[5..7], modifiers)?;
                                changed |= had_selection || live.selection.is_some();
                            }
                        }
                    }
                    let follows = live.display_link || surface.renders_frames;
                    match event {
                        Control::MovePress { .. } if live.pressed_entry.is_some() => handled = true,
                        Control::MovePress { point, .. } if follows && live.pressed_search.is_none() => {
                            changed |= live.page.typing().is_some_and(|field| field.lift_text(point))
                                || super::interaction::select_to(live, point, surface).is_some();
                        }
                        Control::Release { .. } | Control::CancelPress if follows => {
                            live.pressed_entry = None;
                            let held = if surface.renders_frames { modifiers } else { ((modifiers >> 17) & 4) | ((modifiers >> 16) & 16) };
                            changed |= super::interaction::follow_press(live, &event, surface, held).is_some();
                        }
                        _ => {}
                    }
                    if matches!(event, Control::Release { .. }) && live.page.pending_token_field().is_some() {
                        super::interaction::pick_token(live, surface, true)?;
                        changed = true;
                    }
                    let left = if releases { live.page.take_unhandled_link() } else { None };
                    let link = left.filter(|_| surface.renders_frames && live.is_led_by_host());
                    live.page.miss_layers(Vec::new());
                    if let Some((window, topmost)) = policy {
                        live.page.check_press_target(window, topmost);
                    } else if matches!(event, Control::ClickPress { .. }) && live.page.checks_window() {
                        live.page.check_press_target(true, true);
                    }
                    let monitors = matches!(event, Control::ClickPress { .. } | Control::Release { .. } | Control::CancelPress
                        | Control::Pinch { .. } | Control::DragBegin { .. } | Control::DragEnd { .. })
                        && live.page.monitors_pinches().ok()?;
                    let flags = u8::from(allows_focus) | u8::from(monitors) << 1 | u8::from(handled) << 2 | u8::from(selection) << 3
                        | u8::from(live.page.checks_window()) << 4 | u8::from(matches!(route, PointerRoute::Editor(_)) && live.pressed_entry.is_none()) << 5
                        | u8::from(held_thumb || live.page.holds_scroll_thumb()) << 7;
                    live.surface = surface;
                    let hold = match event {
                        Control::ClickPress { .. } => live.page.row_hold().map(|(_, delay)| delay)
                            .or_else(|| live.page.hold_deadline().map(|due| (due - surface.now).max(0.))),
                        _ => None,
                    };
                    match event {
                        Control::ClickPress { point, .. } => live.hold_point = hold.map(|_| point),
                        Control::MovePress { point, .. } if live.hold_point.is_some() => live.hold_point = Some(point),
                        Control::Release { .. } | Control::CancelPress => live.hold_point = None,
                        _ => {}
                    }
                    let cursor = match (shape, point) {
                        (Some(name), _) => name,
                        (_, Some(at)) => live.page.cursor_at(at, buttons).ok()?.unwrap_or("").to_owned(),
                        _ => String::new(),
                    };
                    let bar = match event {
                        Control::Release { point, .. } if held_thumb => live.page.scroll_bar_at(point).ok()?,
                        _ => live.page.shown_scroll_bar(),
                    };
                    let drag = if surface.renders_frames {
                        let revision = live.page.snapshot().ok()?.revision;
                        super::interaction::new_drag_offer(live, revision)
                    } else {
                        None
                    };
                    let dragged = match live.page.left_dragged().filter(|_| surface.renders_frames) {
                        Some(instance) => live.page.snapshot().ok()?.session.instances().get(instance as usize).map(|item| item.identity.0),
                        None => None,
                    };
                    pointer_result = Some((changed, flags, cursor, hold, bar, glass, picked, uncovered, link, drag, dragged));
                }
                [Input::Text("drop"), Input::Text(phase), x, y, kinds, Input::List(paths), Input::Text(content), Input::Text(board)] => {
                    use loom_runtime::controls::{Point, drops::{DropContents, DropKinds}};
                    let point = Point { x: number(x)?, y: number(y)? };
                    let paths = paths.iter().map(|&path| text(path).map(str::to_owned)).collect::<Option<Vec<_>>>()?;
                    let drop = DropContents { kinds: DropKinds::from_bits(integer(kinds)?)?, files: paths, text: content.to_owned(), board: board.to_owned() };
                    verdict = Some(match phase {
                        "over" => live.page.drag_over(point, &drop, live.surface, &mut live.metrics).ok()?,
                        "land" => live.page.drop_at(point, &drop, live.surface, &mut live.metrics).ok()?,
                        "leave" => { live.page.drag_left(&drop, live.surface, &mut live.metrics).ok()?; false }
                        _ => return None,
                    });
                }
                [Input::Text("projectChanges"), Input::Text("fields")] => {
                    live.page.with_session(|s| s.project_field_rows()).ok()?;
                }
                [Input::Text("projectChanges"), rows] => {
                    live.page.project_changes(projected_rows(rows)?, None).ok()?;
                }
                [Input::Text("projectChanges"), rows, Input::Int(id)] => {
                    live.page.project_changes(projected_rows(rows)?, Some(loom_runtime::identity::InstanceId(id as u64))).ok()?;
                }
                [Input::Text("projectChanges"), Input::Int(id), row, target] => {
                    let id = loom_runtime::identity::InstanceId(id as u64);
                    let node = session.list_node(id)?;
                    let (count, window) = session.lazy_rows(id)?;
                    let rows = match (optional_integer::<u32>(row)?, optional_integer::<u32>(target)?) {
                        (None, None) => HostRows { node, range: 0..count, retained: Vec::new() },
                        (Some(index), target) if index < count && target.is_none_or(|to| to < count) => {
                            let retained = session.retained_rows(id)?;
                            let mut indices = Vec::with_capacity(window.len() + retained.len() + 2);
                            indices.extend(window.chain(retained.iter().copied()).filter(|&i| i != index && Some(i) != target));
                            if let Some(to) = target {
                                indices.push(index);
                                if to != index { indices.push(to); }
                            }
                            HostRows::sparse(node, indices)?
                        }
                        _ => return None,
                    };
                    live.page.project_changes(vec![rows], Some(id)).ok()?;
                }
                [Input::Text("leaseLists"), target] => {
                    use super::document::node_facts::{ROW_KEY_IS_LOCAL, rows_and_scrolling};
                    let nodes = match target {
                        Input::Null => vec![session.single_row_list()?],
                        Input::List(nodes) => nodes.iter().copied().map(integer).collect::<Option<Vec<u32>>>()?,
                        _ => return None,
                    };
                    let document = session.document();
                    for &node in &nodes {
                        let item = document.tree.nodes.get(node as usize)?;
                        if rows_and_scrolling(document, item) & ROW_KEY_IS_LOCAL == 0 { return None; }
                    }
                    live.page.with_session(|s| s.lease_lists(nodes)).ok()?;
                    return Some(vec![1]);
                }
                [Input::Text("protectFromCapture"), Input::Int(id), Input::Bool(protected)] => {
                    let changed = live.page.with_session(|s| {
                        Ok(s.protect(loom_runtime::identity::InstanceId(id as u64), protected))
                    }).ok()?;
                    return Some(vec![u8::from(changed)]);
                }
                [Input::Text("retireRows"), Input::Bool(true)] => {
                    live.page.with_session(|s| s.lease_lists(Vec::new())).ok()?;
                    return live.library.released_rows(None).map(|_| vec![1]);
                }
                [Input::Text("retireRows")] => {
                    let gone = live.library.released_rows(Some(session))?;
                    let mut w = frame::Writer(Vec::new());
                    for row in gone { w.put(&row.to_le_bytes())?; }
                    return Some(w.0);
                }
                [Input::Text("placedTree"), settings, Input::List(changes), ref mode @ ..] => {
                    let mut surface = surface(settings)?;
                    let events = changes.iter().map(|&entry| {
                        let &[slot, value] = list(entry)? else { return None };
                        Some(Event::Set(SlotId(integer(slot)?), value))
                    }).collect::<Option<Vec<_>>>()?;
                    if !events.is_empty() {
                        live.page.with_session(|s| s.step(&events)).ok()?;
                    }
                    fit_surface(live, &mut surface, reason)?;
                    perform(live, surface, &[], &[], Output::Advance)?;
                    let snapshot = live.page.snapshot().ok()?;
                    let mut w = frame::Writer(Vec::new());
                    match mode {
                        [] => super::queries::write_row_tree(snapshot.session, snapshot.layout, 0, &mut w)?,
                        [Input::Bool(native)] => picture::write(&snapshot, *native, &mut w)?,
                        _ => return None,
                    }
                    return Some(w.0);
                }
                [Input::Text("place"), settings, Input::List(options), Input::List(previous), Input::List(kept), Input::Bool(later), step, margin] => {
                    let &[Input::Bool(holds_hidden_pages), Input::Bool(resize), Input::Bool(reflow), resize_margin, least, per_view, Input::Bool(fractional), Input::List(hints), ref motion @ ..] = options else { return None };
                    let curve = match motion {
                        [] | [Input::Null] => None,
                        [event] => {
                            let Event::Animate(curve) = super::event(*event, &mut std::iter::empty())? else { return None };
                            Some(curve)
                        }
                        _ => return None,
                    };
                    let heights = row_heights(hints)?;
                    let options = loom_runtime::page::HostPlacement {
                        heights,
                        holds_hidden_pages, resize, reflow, fractional, curve,
                        margin: number(resize_margin).filter(|n| n.is_finite() && *n >= 0.)?,
                        least_pass_limit: integer(least)?,
                        measures_per_view: integer::<usize>(per_view)?.min(64),
                    };
                    let margin = match margin { Input::Null => None, _ => Some(number(margin).filter(|m| m.is_finite() && *m >= 0.)?) };
                    let step = integer::<u8>(step).filter(|&s| s <= 2)?;
                    let kept = kept.iter().map(|&entry| {
                        let &[Input::Int(id), index] = list(entry)? else { return None };
                        Some((id as u64, integer(index)?))
                    }).collect::<Option<Vec<_>>>()?;
                    let previous = previous.iter().map(|&row| {
                        let &[node, id, x, y, shown, keep, offset, reveal, Input::Bool(elastic), Input::Bool(stuck)] = list(row)? else { return None };
                        let values = [number(x)?, number(y)?, number(shown)?, number(keep)?, number(offset)?, number(reveal)?];
                        if !values[..5].iter().all(|v| v.is_finite()) || values[5].is_infinite() { return None }
                        let id = match id { Input::Int(id) => Some(id as u64), Input::Null => None, _ => return None };
                        Some((integer(node)?, id, values, elastic, stuck))
                    }).collect::<Option<Vec<_>>>()?;
                    live.page.set_host_insets(insets(settings)?).ok()?;
                    live.page.set_host_rows(host_rows(settings)?);
                    let layout = &live.page.snapshot().ok()?.layout.layout;
                    let before = [layout.measure_count, layout.place_count, layout.arrange_count, layout.move_count, layout.list_walks];
                    if live.presented == Some(0) { live.presented = None; }
                    let Surface { dark, fields, .. } = live.surface;
                    let surface = Surface { dark, fields, ..surface(settings)? };
                    if let Some(hosted) = &mut live.metrics.hosted { hosted.prepare(&mut live.page, &surface); }
                    live.page.place_host_frames(&mut live.metrics, surface, options, &previous, kept, (later, step, margin)).ok()?;
                    // A legacy place packet doesn't supply an accessibility preference at all.
                    if integer::<u32>(*list(settings)?.get(5)?)? & (1 << 29) != 0 {
                        live.surface.reduces_motion = surface.reduces_motion;
                        live.page.set_host_reduced_motion(surface.reduces_motion);
                    }
                    live.surface.now = surface.now;
                    let layout = &live.page.snapshot().ok()?.layout.layout;
                    let after = [layout.measure_count, layout.place_count, layout.arrange_count, layout.move_count, layout.list_walks];
                    let flags = u8::from(live.page.snapshot().ok()?.layout.awaits_rows())
                        | (u8::from(layout.has_deferred_resize()) << 1)
                        | (u8::from(layout.rows_resized) << 2);
                    placement = Some((before, after, flags));
                    if live.metrics.missing { return None; }
                }
                [Input::Text("render"), settings, moved, ref args @ ..] => {
                    let (args, pins) = match args {
                        [rest @ .., Input::List(data)] if data.len() == 4 => (rest, Some(*data)),
                        _ => (args, None),
                    };
                    let (appearance, motion) = match args {
                        [Input::List([colors, backdrop]), rest @ ..] => (Some((*colors, *backdrop)), rest),
                        _ => (None, args),
                    };
                    let events = match motion {
                        [] => None,
                        [duration] => {
                            let duration = number(*duration).filter(|&t| t.is_finite() && t > 0.)?;
                            Some([Event::Animate(Curve::named("easeOut", duration, 0.)), Event::Refresh])
                        }
                        _ => return None,
                    };
                    let scrolls = list(moved)?
                        .iter()
                        .map(|&entry| {
                            let &[instance, delta, ref origin @ ..] = list(entry)? else { return None };
                            let instance = integer::<u32>(instance)?;
                            let distance = match origin {
                                [] => number(delta)?,
                                &[start] | &[start, _] => {
                                    let view = live.page.snapshot().ok()?.layout;
                                    let e = view.element(instance as usize)?;
                                    let current = view.layout.tree.scroll(e)?;
                                    let start = number(start)?;
                                    let anchor = live.scrolls.anchors.get(&view.identity(e));
                                    let distance = if let Some(&row) = origin.get(1) {
                                        let anchor = anchor?;
                                        let (_, index, place) = anchor.row?;
                                        if anchor.origin != start || index != integer::<usize>(row)? { return None }
                                        place - number(delta)?
                                    } else {
                                        number(delta)?
                                    };
                                    if start == current.offset.y && live.page.was_told(view.identity(e), start + distance) {
                                        return Some(Scroll { instance, distance: 0. });
                                    }
                                    let before = anchor.map_or(0., |anchor| {
                                        if start == anchor.origin { anchor.placed.unwrap_or(anchor.shift) } else { anchor.shift }
                                    });
                                    distance + (start - current.offset.y) + (current.anchor_shift - before)
                                }
                                _ => return None,
                            };
                            Some(Scroll { instance, distance })
                        })
                        .collect::<Option<Vec<_>>>()?;
                    let mut surface = surface(settings)?;
                    if surface.layout_only { surface.now = live.surface.now; }
                    let keeps_app_words = matches!(list(settings)?.get(8), Some(Input::Bool(true)));
                    let (insets, rows, pause) = (insets(settings)?, host_rows(settings)?, loop_pause(settings)?);
                    if keeps_app_words {
                        (surface.indicator, surface.draws_below) = (live.surface.indicator, live.surface.draws_below);
                    }
                    if let Some((colors, backdrop)) = appearance {
                        live.page.validate_render(surface, &scrolls, insets).ok()?;
                        theme(live, colors, backdrop)?;
                    }
                    if !keeps_app_words {
                        live.page.set_host_insets(insets).ok()?;
                    }
                    live.page.set_scroller_insets(scroller_insets(settings)?);
                    live.page.set_looks_ahead(looks_ahead(settings));
                    let flags: u32 = integer(*list(settings)?.get(5)?)?;
                    live.display_link = flags & (1 << 25) != 0;
                    live.page.set_routes_keys(!live.display_link);
                    live.page.follow_frame_ticks(live.display_link, flags & 1024 != 0);
                    live.page.set_flat_tabs(flags & 2048 != 0);
                    live.page.set_tab_motion(flags & 131072 != 0);
                    live.page.set_lifts_over_media(flags & 2097152 != 0);
                    live.page.set_host_rows(rows);
                    live.page.set_loop_pause(pause);
                    if let Some(names) = host_texts(settings)? {
                        live.register_host_texts(&names);
                    }
                    live.page.forget_loose_codes(surface);
                    let pending = live.page.begin_host_frame();
                    let events: Vec<Event<'_>> = match events {
                        Some(events) => events.into(),
                        None if pending => vec![Event::Refresh],
                        None => Vec::new(),
                    };
                    fit_surface(live, &mut surface, reason)?;
                    if live.screen_stack.is_some() {
                        perform(live, surface, &events, &scrolls, Output::Advance)?;
                    } else if let Some(split) = crate::split::show(live.split, id, Some(surface.now)) {
                        let slot = crate::split::view_slot(live.page.session().document());
                        split.tell(slot, |told| {
                            let events: Vec<_> = events.iter().cloned().chain(told).collect();
                            perform(live, surface, &events, &scrolls, Output::Advance)
                        }).or_else(|| crate::split::with(live.split, |split| {
                            split.draw_again();
                            None
                        }))?;
                    } else if pins.is_some() && appearance.is_none() && events.is_empty() && scrolls.is_empty()
                        && live.page.pin_geometry_is_current(surface) {
                        live.surface = surface;
                    } else {
                        perform(live, surface, &events, &scrolls, Output::Advance)?;
                    }
                    if let Some(carried) = live.carried.take() {
                        carried.place(live, surface);
                        perform(live, surface, &[], &[], Output::Advance)?;
                    }
                    let shown = live.page.snapshot().ok()?;
                    if shown.layout.asks_for_more() && shown.session.effects().is_empty() {
                        perform(live, surface, &[], &[], Output::Advance)?;
                    }
                    let drawn = live.page.revision().ok()?;
                    live.drop_guarded();
                    if (live.display_link || !live.is_led_by_host()) && super::interaction::mark_field(live).is_none()
                        && (live.selection.is_none() || live.mark_selection().is_none()) {
                        live.page.mark_text(None, Vec::new());
                    }
                    live.show_found();
                    live.page.show_marks_since(drawn);
                    if let Some(settings) = pins { pins::render(live, surface, settings, &mut layers)?; }
                }
                [Input::Text("theme"), colors, backdrop] => theme(live, colors, backdrop)?,
                [Input::Text("mediaChanged"), Input::Null] => {
                    if let Some(host) = &mut live.metrics.hosted {
                        host.pictures.clear();
                        host.controls.clear();
                    }
                    live.page.invalidate_host_resources();
                    return Some(vec![1]);
                }
                [Input::Text("mediaChanged"), Input::List(names)] => {
                    super::media_slots::changed(&mut live.page, names)?;
                    return Some(vec![1]);
                }
                [Input::Text("mediaChanged"), Input::List([]), Input::Bool(true)] => {
                    live.stirs += 1;
                    return Some(vec![1]);
                }
                [Input::Text("rowHeights"), Input::List(hints)] => {
                    live.page.set_host_heights(row_heights(hints)?);
                    return Some(vec![1]);
                }
                [Input::Text("rowMoves"), flags, backdrop] => {
                    let backdrop = match backdrop {
                        Input::Text(token) => Some(token),
                        Input::Null => None,
                        _ => return None,
                    };
                    let flags = integer::<u8>(flags)?;
                    live.page.suppress_row_motion(flags & 2 != 0);
                    live.page.hold_row_content(flags & 4 != 0);
                    live.page.follow_row_moves(flags & 1 != 0, backdrop);
                    return Some(vec![1]);
                }
                [Input::Text("bindings"), Input::List(entries), ref scope @ ..] => {
                    let scope = match scope {
                        [] => None,
                        [Input::Null] => Some(None),
                        [id] => Some(Some((*find::<loom_runtime::DocumentScope>(integer::<u64>(*id)?)?).clone())),
                        _ => return None,
                    };
                    let bindings = entries.iter().copied().map(binding).collect::<Option<Vec<_>>>()?;
                    live.page.with_session(|s| {
                        s.replace_bindings(&bindings)?;
                        if let Some(scope) = scope {
                            s.set_environment_scope(scope);
                        }
                        Ok(())
                    }).ok()?;
                    return Some(vec![1]);
                }
                [Input::Text("attachScope"), scope_id] => {
                    let scope = find::<loom_runtime::DocumentScope>(integer::<u64>(scope_id)?)?;
                    return Some(vec![u8::from(live.page.attach_scope(&scope))]);
                }
                [Input::Text("detachScope"), scope_id] => {
                    let scope = find::<loom_runtime::DocumentScope>(integer::<u64>(scope_id)?)?;
                    live.page.detach_scope(&scope);
                    return Some(vec![1]);
                }
                [Input::Text("suspend"), ref kept @ ..] => {
                    live.page.suspend_sources();
                    let forgets = match kept {
                        [] | [Input::Bool(true)] => false,
                        [Input::Bool(false)] => true,
                        _ => return None,
                    };
                    live.page
                        .with_session(|s| {
                            if forgets {
                                s.forget_clocks();
                            }
                            Ok(())
                        })
                        .ok()?;
                    return deadline(live);
                }
                [Input::Text("resume"), ref time @ ..] => {
                    let time = match time {
                        [] => None,
                        &[time] => Some(moment(time)?),
                        _ => return None,
                    };
                    live.page
                        .with_session(|s| {
                            if let Some((now, wall)) = time {
                                s.set_clock(now, wall)?;
                            }
                            s.activate_sources()
                        })
                        .ok()?
                }
                [Input::Text("awaiting"), request, branch] => {
                    let waiting = session.awaiting(integer(request)?, integer(branch)?);
                    *reason = Reason::Stale;
                    return waiting.then(Vec::new);
                }
                [Input::Text("timers")] => {
                    let timers = session.timers();
                    let mut out = frame::Writer(Vec::new());
                    out.count(timers.len())?;
                    for (id, kind, key) in timers {
                        out.u64(id)?;
                        out.byte(kind)?;
                        out.byte(u8::from(key.is_some()))?;
                        if let Some(key) = key { out.string(key)?; }
                    }
                    return Some(out.0);
                }
                [Input::Text("awaits")] => {
                    let pending = session.pending_awaits();
                    let mut out = frame::Writer(Vec::new());
                    out.count(pending.len())?;
                    for (id, exclusive, timed, target) in pending {
                        out.u64(id)?;
                        out.byte(u8::from(exclusive))?;
                        out.byte(u8::from(timed))?;
                        out.string(target)?;
                    }
                    return Some(out.0);
                }
                [Input::Text("sleeping")] => {
                    let mut out = frame::Writer(Vec::with_capacity(4));
                    out.count(session.sleeping_calls())?;
                    return Some(out.0);
                }
                [Input::Text("pauseFrames"), seconds] => {
                    let seconds = number(seconds)?;
                    live.page
                        .with_session(|s| {
                            s.pause_frames(seconds);
                            Ok(())
                        })
                        .ok()?;
                    return Some(vec![1]);
                }
                [Input::Text("awaitTimeout"), seconds] => {
                    let seconds = number(seconds)?;
                    live.page.with_session(|s| s.set_default_await_timeout(seconds)).ok()?;
                    return Some(vec![1]);
                }
                [Input::Text("waive"), id] => {
                    let id = integer(id)?;
                    live.page
                        .with_session(|s| {
                            s.waive_timeout(id);
                            Ok(())
                        })
                        .ok()?;
                    return Some(vec![1]);
                }
                [Input::Text(control @ ("cancel" | "cancelAwaits"))] => {
                    live.page
                        .with_session(|s| {
                            if control == "cancel" {
                                s.cancel_timers();
                            } else {
                                s.cancel_awaits();
                            }
                            Ok(())
                        })
                        .ok()?;
                    return deadline(live);
                }
                [Input::Text("navigation"), ref args @ ..] => return screen_stack::request(live, args),
                [Input::Text("modal"), ref args @ ..] => return modal::request(live, args),
                [Input::Text("flight"), ref args @ ..] => flights::deliver(live, args, &mut flights)?,
                [Input::Text("catch"), ref args @ ..] => flight_deck::catch(live, args, &mut flights)?,
                [Input::Text("rule"), time, name, args, slot] => {
                    let slot = integer::<usize>(slot).filter(|&i| i < session.state().len())?;
                    let now = number(time)?;
                    let event = Event::Handler(text(name)?, list(args)?);
                    live.page.with_session(|s| s.step_at(now, vec![event], false, false, false)).ok()?;
                    let session = live.page.snapshot().ok()?.session;
                    let mut writer = frame::Writer(Vec::with_capacity(32));
                    writer.floats(&[session.next_deadline().unwrap_or(f64::INFINITY)])?;
                    writer.value(session.values(), *session.state().get(slot)?, 0)?;
                    return Some(writer.0);
                }
                [Input::Text("tick"), id, time] => {
                    let (now, wall) = moment(time)?;
                    let event = Event::Timer(integer(id)?);
                    if !session.accepts_callback(&event) {
                        *reason = Reason::Stale;
                        return None;
                    }
                    live.page
                        .with_session(|s| {
                            s.set_clock(now, wall)?;
                            s.step(&[event])
                        })
                        .ok()?;
                }
                [Input::Text("send"), time, input, ref options @ ..] => {
                    let (hosted, tracing) = match options {
                        [] => (false, false),
                        [Input::Bool(enabled)] => (*enabled, false),
                        [Input::Bool(enabled), Input::Bool(trace)] => (*enabled, *trace),
                        _ => return None,
                    };
                    let (now, wall) = if matches!(time, Input::Null) { (session.now(), None) } else { moment(time)? };
                    if let &[Input::Int(13), batch_id, index] = list(input)? {
                        let batch = find::<ScopeBatch>(integer::<u64>(batch_id)?)?;
                        let message = batch.messages.get(integer::<usize>(index)?)?;
                        if live.page.document_scope() == Some(&batch.scope) {
                            live.page
                                .with_session(|s| {
                                    s.set_wall(now, wall);
                                    s.step_at(
                                        now,
                                        vec![Event::ScopeMessage(&message.topic, &message.payload)],
                                        hosted,
                                        tracing,
                                        false,
                                    )?;
                                    Ok(())
                                })
                                .map_err(|error| limit_reason(error, true, reason))
                                .ok()?;
                            if live.page.begin_idle_effects(before) {
                                super::effects::sync(&mut live.page);
                            }
                        }
                    } else if let [Input::Int(14)] = list(input)? {
                        verdict = Some(hear_media(live, now, wall, hosted, tracing).map_err(|error| limit_reason(error, false, reason)).ok()?);
                        if live.page.begin_idle_effects(before) {
                            super::effects::sync(&mut live.page);
                        }
                    } else {
                    let (input, asked) = match list(input)? {
                        [event @ .., Input::Int(11), _, _, Input::Text(_), Input::List(_)] if !event.is_empty() => {
                            let (event, curve) = list(input)?.split_at(event.len());
                            (Input::List(event), Some(super::event(Input::List(curve), &mut std::iter::empty())?))
                        }
                        _ => (input, None),
                    };
                    let mut has_new_fonts = false;
                    let input = match list(input)? {
                        [Input::Int(10)] => {
                            live.library.forget_system();
                            input
                        }
                        [Input::Int(0), slot, Input::Record(_), Input::Bool(true)] => {
                            record = Some((SlotId(integer(*slot)?), Vec::new()));
                            Input::List(&list(input)?[..3])
                        }
                        [Input::Int(7), _, _, Input::Null, _, Input::Text("moves")] => {
                            moved_rows = Some(frame::Writer(Vec::new()));
                            Input::List(&list(input)?[..5])
                        }
                        [Input::Int(7), slot, Input::Null, _, _, Input::Bool(true)] => {
                            let Value::List(rows) = session.state().get(integer::<usize>(*slot)?)? else { return None };
                            positions = Some((rows.count, 0, Vec::new()));
                            Input::List(&list(input)?[..5])
                        }
                        [Input::Int(10), fonts] => {
                            live.library.forget_translations();
                            live.library.set_fonts(*fonts)?;
                            has_new_fonts = true;
                            Input::List(&list(input)?[..1])
                        }
                        _ => input,
                    };
                    let ops = match *list(input)? {
                        [Input::Int(7), slot, field, Input::Null, Input::List([Input::List(change @ [Input::Int(5), _, Input::List(_), _])])] =>
                            keyed_splice(session, slot, field, change, reason)?,
                        [Input::Int(7), _, _, _, entries] => list(entries)?
                            .iter()
                            .copied()
                            .map(list_operation)
                            .collect::<Option<Vec<_>>>()?,
                        _ => Vec::new(),
                    };
                    if positions.is_some() && ops.iter().any(|op| matches!(op, ListOp::Splice { .. })) {
                        return None;
                    }
                    let mut updates = Vec::new();
                    let command = match *list(input)? {
                        [Input::Int(0), Input::Null, width, height] => {
                            let size = loom_runtime::layout::box_model::Size { width: number(width)?, height: number(height)? };
                            let mut slots = session.view_size_updates(size).ok()?.into_iter().flatten()
                                .map(|(slot, value)| Event::Set(slot, Input::Int(value)));
                            let first = slots.next().unwrap_or(Event::Clock(now));
                            updates.extend(slots);
                            first
                        }
                        [Input::List([Input::Int(9), action, Input::List(args)]), ref more @ ..] => {
                            let action = ActionId(integer(*action)?);
                            for &entry in more {
                                let &[Input::Int(9), id, Input::List(arguments)] = list(entry)? else { return None };
                                if ActionId(integer(id)?) != action { return None }
                                updates.push(Event::ActionFor(action, arguments, ""));
                            }
                            Event::ActionFor(action, args, "")
                        }
                        [Input::List([Input::Int(0), slot, value]), ref more @ ..] => {
                            for &entry in more {
                                let &[Input::Int(0), id, v] = list(entry)? else { return None };
                                updates.push(Event::Set(SlotId(integer(id)?), v));
                            }
                            Event::Set(SlotId(integer(*slot)?), *value)
                        }
                        [Input::Int(3), Input::Null, property, args, Input::Int(identity)] => Event::ActivateWith {
                            instance: session.instances().iter().position(|item| item.identity.0 == u64::from(identity as u32))? as u32,
                            property: integer(property)?,
                            arguments: list(args)?,
                        },
                        [Input::Int(9), action, args, Input::Text(name), Input::Bool(true)] => {
                            Event::UserAction(ActionId(integer(action)?), list(args)?, name)
                        }
                        [Input::Int(9), action, args, Input::Text(name)] => {
                            Event::ActionFor(ActionId(integer(action)?), list(args)?, name)
                        }
                        [Input::Int(9), action, args] | [Input::Int(9), action, args, Input::Null] => {
                            Event::Action(ActionId(integer(action)?), list(args)?)
                        }
                        [Input::Int(12), slot, Input::Null, _, _, rows] => Event::Set(SlotId(integer(slot)?), rows),
                        [Input::Int(12), slot, _, head, tail, items] => Event::Edit {
                            slot: SlotId(integer(slot)?),
                            head: integer(head)?,
                            tail: integer(tail)?,
                            items: list(items)?,
                        },
                        _ => event(input, &mut std::iter::once(ops.as_slice()))?,
                    };
                    if !session.accepts_callback(&command) {
                        *reason = Reason::Stale;
                        return None;
                    }
                    if matches!(command, Event::Refresh)
                        && let Some(host) = &mut live.metrics.hosted
                        && !host.controls.is_empty()
                    {
                        host.controls.clear();
                        live.page.invalidate_host_layout();
                    }
                    if has_new_fonts {
                        if let Some(hosted) = &mut live.metrics.hosted { hosted.context = None; }
                        live.page.fonts_changed();
                    }
                    let action = matches!(command, Event::Action(..) | Event::ActionFor(..) | Event::UserAction(..));
                    let written = match *list(input)? {
                        [Input::Int(12), slot, known, ..] => Some((SlotId(integer(slot)?), optional_integer(known)?)),
                        _ => None,
                    };
                    if let Some(split) = crate::split::show(live.split, id, None) {
                        let slot = crate::split::view_slot(live.page.session().document());
                        split.tell(slot, |told| {
                            live.page.with_session(|s| s.step_at(now, told, hosted, false, false))
                        }).ok()?;
                    }
                    live.page
                        .with_session(|s| {
                            s.set_wall(now, wall);
                            let was = written.and_then(|(slot, _)| s.slot_revision(slot));
                            let current = s.next_deadline().is_none_or(|due| due > now);
                            let stale = written.is_some_and(|(_, known)| known.is_some() && (known != was || !current));
                            if stale || matches!(command, Event::Clock(_)) {
                                s.step_at(now, Vec::new(), hosted, tracing, false)?;
                                revision_result = stale.then_some(0);
                                return Ok(());
                            }
                            if let (Some(rows), Event::ListOps { slot, field, ops, .. }) = (&mut moved_rows, &command) {
                                for at in s.bound_lists(*slot, *field)? {
                                    let id = s.instances()[at as usize].identity;
                                    for (op, change) in ops.iter().enumerate() {
                                        let ListOp::Move { key, from, .. } = *change else { continue };
                                        let hint = from.and_then(|i| u32::try_from(i).ok());
                                        if let Ok(Some(index)) = s.row_key_index(id, key, hint) {
                                            rows.u64(id.0).and_then(|_| rows.count(op)).and_then(|_| rows.u32(index))
                                                .ok_or(loom_runtime::values::Error::Limit("row moves"))?;
                                        }
                                    }
                                }
                            }
                            let events = asked.into_iter().chain([command]).chain(updates).collect();
                            let edits = s.step_at(now, events, hosted, tracing, (positions.is_some() || record.is_some()) && current)?;
                            if let Some((_, count, resolved)) = &mut positions {
                                let expected = ops.len() + ops.iter().filter(|op| matches!(op, ListOp::Move { .. })).count();
                                if current && edits.len() == expected {
                                    *resolved = edits;
                                    *count = ops.len();
                                }
                            } else if let Some((_, fields)) = &mut record {
                                *fields = edits;
                            }
                            revision_result = written.map(|(slot, known)| s.slot_revision(slot).filter(|_| known.is_some() || s.slot_revision(slot) != was).unwrap_or(0));
                            Ok(())
                        })
                        .map_err(|error| limit_reason(error, action, reason))
                        .ok()?;
                    if live.page.begin_idle_effects(before) {
                        super::effects::sync(&mut live.page);
                    }
                    }
                }
                _ => return None,
            }
            let mut reply = outcome(live, before, prefix)?;
            let session = live.page.session();
            if let Some((slot, fields)) = record {
                let mut writer = frame::Writer(reply);
                writer.count(fields.len())?;
                if !fields.is_empty() {
                    let Value::Record(id) = *session.state().get(slot.0 as usize)? else { return None };
                    let values = session.values();
                    let keys = values.record(id).ok()?.0;
                    for index in fields { writer.string(values.string(*keys.get(index)?).ok()?)?; }
                }
                return Some(writer.0);
            }
            if let Some(rows) = moved_rows {
                let mut writer = frame::Writer(reply);
                writer.put(&rows.0)?;
                return Some(writer.0);
            }
            if let Some((old, count, resolved)) = positions {
                let mut writer = frame::Writer(reply);
                writer.u32(old)?;
                writer.count(count)?;
                for position in resolved { writer.count(position)?; }
                return Some(writer.0);
            }
            reply.extend(flights.0);
            reply.extend(layers.0);
            reply.extend(verdict.map(u8::from));
            reply.extend(revision_result.into_iter().flat_map(u64::to_le_bytes));
            if let Some((before, after, flags)) = placement {
                for (start, end) in before.into_iter().zip(after) {
                    reply.extend(u32::try_from(end.checked_sub(start)?).ok()?.to_le_bytes());
                }
                reply.push(flags);
            }
            if let Some((changed, flags, cursor, hold, bar, glass, picked, uncovered, link, drag, dragged)) = pointer_result {
                let mut writer = frame::Writer(reply);
                writer.byte(u8::from(changed) | u8::from(link.is_some()) << 1 | u8::from(drag.is_some()) << 2 | u8::from(dragged.is_some()) << 3)?;
                writer.byte(flags | u8::from(picked.is_some()) << 6)?;
                writer.string(&cursor)?;
                writer.floats(&[hold.unwrap_or(-1.)])?;
                writer.u32(bar.unwrap_or(u32::MAX))?;
                if let Some(dragged) = dragged { writer.u64(dragged)?; }
                if let Some((id, index)) = picked { writer.u64(id)?; writer.count(index)?; }
                if let Some(glass) = glass { writer.put(&glass)?; }
                if let Some(name) = uncovered { writer.string(&name)?; }
                if let Some(link) = link { writer.string(&link)?; }
                if let Some(drag) = drag { writer.string(&drag)?; }
                return Some(writer.0)
            }

            Some(reply)
        });
        if restore_missed && result.is_none() {
            live.page.miss_layers(Vec::new());
        }
        result
    })
}
