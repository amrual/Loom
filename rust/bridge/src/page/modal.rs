use super::{Event, Input, LivePage, Page, Value, frame::Writer, integer, library, list, number};
use Input::{Bool, Int, List, Null, Record, Text};
use loom_motion::modal::{
    order::Member,
    stack::{Bindings, Change, Layer, Phase, Presentation, Sheet, Source, Stack, Target},
};

#[cfg(test)]
mod replay;

fn target(value: Input<'_>) -> Option<Target> {
    let &[window, owner, generation] = list(value)? else { return None };
    Some(Target { window: integer(window)?, owner: integer(owner)?, generation: integer(generation)? })
}

fn identity(id: Target) -> [Input<'static>; 3] {
    [id.window, id.owner, id.generation].map(|n| Int(n as i64))
}

fn optional<'a>(id: &'a Option<[Input<'static>; 3]>) -> Input<'a> {
    id.as_ref().map_or(Null, |v| List(v))
}

fn reply(fields: &[(&str, Input<'_>)]) -> Option<Vec<u8>> {
    let mut w = Writer(Vec::new());
    library::input(&mut w, Record(fields))?;
    Some(w.0)
}

fn plan(page: &mut Page<'_>, name: &str, args: &[Input<'_>]) -> Option<Value> {
    let doc = page.session().document();
    let slot = doc.slots.iter().position(|s| doc.constants.string(s.name) == Some("plan"))?;
    page.with_session(|s| s.step(&[Event::Handler(name, args)])).ok()?;
    page.session().state().get(slot).copied()
}

fn with_plan(page: &Page<'_>, plan: Value, fields: &[(&str, Input<'_>)]) -> Option<Vec<u8>> {
    let Value::Record(id) = plan else { return None };
    let values = page.session().values();
    let (keys, items) = values.record(id).ok()?;
    let mut w = Writer(Vec::new());
    w.fields(keys.len() + fields.len())?;
    for (&key, &item) in keys.iter().zip(items) {
        w.string(values.string(key).ok()?)?;
        w.value(values, item, 1)?;
    }
    for &(key, item) in fields {
        w.string(key)?;
        library::input(&mut w, item)?;
    }
    Some(w.0)
}

fn state(
    stack: &Stack,
    window: u64,
    parent: Option<u64>,
    write: impl FnOnce(&[(&str, Input<'_>)]) -> Option<Vec<u8>>,
) -> Option<Vec<u8>> {
    let (covered, front) = stack.navigation(window);
    let placed = stack.placed_top(window).map(identity);
    let top = stack.top(window).map(identity);
    let front = front.map(identity);
    let listener = |event| stack.listeners(window, event).0.map(|s| identity(s.id));
    let escape = listener("escape");
    let keys = listener("any");
    let (enter, fallback) = stack.listeners(window, "enter");
    let enter = enter.map(|s| identity(s.id));
    let fallback = fallback.map(identity);
    let closing: Vec<_> = stack.closing_press(window).map(identity).collect();
    let finish: Vec<_> = closing.iter().map(|id| List(id)).collect();
    let blur = stack.blur(window).map(identity);
    let covers: Vec<_> = stack.covers(window).map(identity).collect();
    let covers: Vec<_> = covers.iter().map(|id| List(id)).collect();
    let blockers: Vec<_> = stack.active(window).rev()
        .filter(|s| s.parent == 0 && s.bindings.blocks)
        .map(|s| Int(s.id.owner as i64))
        .collect();
    let fields = [
        ("blockers", List(&blockers)),
        ("covered", Bool(covered)),
        ("navigationException", optional(&front)),
        ("escape", optional(&escape)),
        ("keys", optional(&keys)),
        ("enter", optional(&enter)),
        ("guard", optional(&fallback)),
        ("finish", List(&finish)),
        ("top", optional(&top)),
        ("placedTop", optional(&placed)),
        ("blur", optional(&blur)),
        ("covers", List(&covers)),
    ];
    let Some(parent) = parent else { return write(&fields) };
    let focus = stack.focused(window).map(identity);
    let cover = stack.cover(window, parent).map(identity);
    let visible = if parent == 0 { stack.accessible(window) } else { None };
    let active: Vec<_> = stack.active(window).map(|s| identity(s.id)).collect();
    let active: Vec<_> = active.iter().map(|id| List(id)).collect();
    let layer = |l: &Layer| match *l {
        Layer::Root { id, .. } => [Text("root"), Int(id.owner as i64), Int(id.generation as i64)],
        Layer::Content(t) => [Text("content"), Int(t.owner as i64), Int(t.generation as i64)],
        Layer::Floating(id) => [Text("floating"), Int(id as i64), Null],
    };
    let layers: Vec<_> = stack.layers(window, parent).iter().map(layer).collect();
    let spoken: Vec<_> = visible.iter().flatten().map(layer).collect();
    let layers: Vec<_> = layers.iter().map(|l| List(l)).collect();
    let spoken: Vec<_> = spoken.iter().map(|l| List(l)).collect();
    write(&[&fields[..], &[
        ("active", List(&active)),
        ("focus", optional(&focus)),
        ("cover", optional(&cover)),
        ("layers", List(&layers)),
        ("accessible", if visible.is_some() { List(&spoken) } else { Null }),
    ]].concat())
}

fn fact<'a>(facts: Input<'a>, name: &str) -> Option<Input<'a>> {
    let Record(fields) = facts else { return None };
    fields.iter().find(|(key, _)| *key == name).map(|&(_, value)| value)
}

pub(super) fn request(live: &mut LivePage, args: &[Input<'_>]) -> Option<Vec<u8>> {
    let stack = live.modal_stack.get_or_insert_default();
    let page = &mut live.page;
    let mut change = Change::default();
    let mut motion = "none";
    let mut landing_plan = None;
    let mut landing_target = None;
    let mut changed = None;
    match *args {
        [Text("sheet"), id, parent, facts, full, bounds, inset, button, region] => {
            let flag = |name, missing| match fact(facts, name) {
                Some(Bool(given)) => Bool(given),
                _ => Bool(missing),
            };
            let animated = flag("animated", true);
            let focus = match fact(facts, "focus") {
                Some(Null) => Null,
                _ => flag("focus", true),
            };
            let bind = [
                Bool(true),
                flag("keys", true),
                flag("redirects", false),
                flag("overlay", false),
                focus,
                Bool(false),
            ];
            let kind = fact(facts, "motion").filter(|kind| matches!(kind, Text(_)));
            let motion = [
                ("motion", kind.unwrap_or(Text("bottom"))),
                ("from", fact(facts, "from").unwrap_or(Null)),
                ("animated", animated),
                ("focus", focus),
            ];
            return request(live, &[
                Text("open"),
                id,
                parent,
                List(&[]),
                fact(facts, "priority").filter(|p| matches!(p, Int(_))).unwrap_or(Int(0)),
                List(&bind),
                List(&[bounds, inset, full, bounds]),
                Bool(false),
                Int(0),
                List(&[animated, button, region, Bool(false), Bool(false)]),
                Record(&motion),
            ]);
        }
        [
            Text("open"),
            id,
            parent,
            List(covered),
            Int(priority),
            List(bind),
            List(root),
            Bool(blur),
            alpha,
            List([Bool(animated), Bool(button), Bool(region), Bool(dynamic), Bool(placed)]),
            ref facts @ ..,
        ] => {
            let facts = match facts {
                [Record(facts)] => facts,
                _ => &[][..],
            };
            let &[List(_), _, Bool(full), List(_)] = root else { return None };
            let id = target(id)?;
            let &[Bool(_), Bool(_), Bool(_), Bool(overlay), Null | Bool(_), Bool(below)] = bind else {
                return None;
            };
            let mut also = [None; 2];
            for (slot, &window) in covered.iter().enumerate() {
                *also.get_mut(slot)? = Some(integer(window)?);
            }
            let member = Member { full, blur, alpha: number(alpha)?, ..Member::default() };
            let result = plan(page, "modalBindings", bind)?;
            let values = page.session().values();
            let flag = |name| Some(values.lookup(result, name).ok()? == Value::Bool(true));
            let bindings = Bindings {
                blocks: flag("blocks")?,
                preview: flag("preview")?,
                escape: flag("escape")?,
                enter: flag("enter")?,
                any: flag("any")?,
                pointer: flag("pointer")?,
                priority,
                closable: true,
                ..Bindings::default()
            };
            stack.open(id, integer(parent)?, also, overlay, bindings, member);
            stack.sheet_mut(id)?.presentation = Presentation {
                animated: *animated,
                full,
                below,
                button: *button,
                region: *region,
                dynamic: *dynamic,
                placed: *placed,
                ..Presentation::default()
            };
            let (action, consume) = input(page, stack.sheet(id)?, "any")?;
            let any = [("action", Text(&action)), ("consume", Bool(consume))];
            let layout = plan(page, "modalRoot", root)?;
            return state(stack, id.window, None, |window| {
                let fields = [
                    ("window", Record(window)),
                    ("blocks", Bool(bindings.blocks)),
                    ("preview", Bool(bindings.preview)),
                    ("responder", Bool(bindings.enter)),
                    ("escape", Bool(bindings.escape)),
                    ("anyKey", if bindings.any { Record(&any) } else { Null }),
                    ("enter", Bool(bindings.enter)),
                    ("pointer", Bool(bindings.pointer)),
                ];
                with_plan(page, layout, &[&fields[..], facts].concat())
            });
        }
        [Text("present"), id, kind @ Text(_), reduced @ Bool(_), layer] => {
            let Some(sheet) = stack.sheet_mut(target(id)?).filter(|s| s.phase == Phase::Waiting) else {
                return reply(&[]);
            };
            let options = &mut sheet.presentation;
            let plain = options.below || sheet.bindings.pointer;
            let args = [
                kind, Bool(options.animated), reduced, Bool(options.full), Bool(plain),
                Bool(sheet.overlay), layer, Bool(options.button), Bool(options.region),
                Bool(options.dynamic), Bool(options.placed),
            ];
            let result = plan(page, "modalPresentation", &args)?;
            let values = page.session().values();
            let field = |key| values.lookup(result, key).ok();
            options.standalone = match values.text(field("standalone")?).ok()?.as_str() {
                _ if !options.below => "none",
                "below" => "below",
                "above" => "above",
                "none" => "none",
                _ => return None,
            };
            options.ask_button = field("source")? == Value::Bool(true);
            options.ask_region = field("region")? == Value::Bool(true);
            options.snapshot = field("snapshot")? == Value::Bool(true);
            options.layer = match field("layer")? {
                Value::Double(n) => Some(n),
                Value::Int(n) => Some(n as f64),
                Value::Null => None,
                _ => return None,
            };
            return with_plan(page, result, &[]);
        }
        [Text("ready"), id, source, focus, floating, bounds, inset] => {
            let id = target(id)?;
            if let Some(sheet) = stack.sheet(id).filter(|s| s.phase == Phase::Waiting) {
                let options = sheet.presentation;
                let parent = sheet.parent;
                if let List(views) = floating {
                    let views = views.iter().map(|&v| integer(v)).collect::<Option<Vec<_>>>()?;
                    stack.sync_floating(id.window, parent, &views);
                }
                let focus = match focus {
                    Null => None,
                    Bool(take) => Some(take),
                    _ => return None,
                };
                let pending = if options.ask_button && !matches!(source, Null) {
                    motion = "grow";
                    Some(Source::Button(integer(source)?))
                } else if options.ask_region {
                    motion = "region";
                    Some(Source::Region)
                } else {
                    if options.snapshot {
                        motion = "snapshot";
                    }
                    None
                };
                let layout = plan(page, "modalRoot", &[bounds, inset, Bool(options.full), bounds])?;
                change = stack.ready(id, options.standalone, pending, focus);
                let dimmed = change.dimmed.map(identity);
                return state(stack, id.window, None, |window| {
                    with_plan(page, layout, &[
                        ("window", Record(window)),
                        ("insertBefore", change.insert_before.map_or(Null, |k| Int(k as i64))),
                        ("dimmed", optional(&dimmed)),
                        ("motion", Text(motion)),
                        ("takeFocus", change.take_focus.map_or(Null, Bool)),
                    ])
                });
            }
        }
        [Text("started"), id, Bool(success), Bool(callback), ref region @ ..] => {
            let live = match region {
                [] => false,
                [Bool(live)] => *live,
                _ => return None,
            };
            change = stack.started(target(id)?, success, callback, live);
        }
        [Text("appeared"), id, Bool(covers), Bool(hidden)] => stack.appeared(target(id)?, covers, hidden),
        [Text("close"), id, Bool(key), ref settings @ ..] => {
            let id = target(id)?;
            let (animated, common, reduced) = match settings {
                [Bool(common), Bool(reduced)] => (true, *common, *reduced),
                [animated, morphs, Bool(reduced)] => {
                    let animated = !matches!(animated, Bool(false));
                    (animated, animated && !matches!(morphs, Bool(false)), *reduced)
                }
                _ => return None,
            };
            if let Some(sheet) = stack.sheet_mut(id).filter(|s| s.phase != Phase::Closing) {
                let options = &mut sheet.presentation;
                let plain = options.below || sheet.bindings.pointer;
                let args = [
                    Bool(common), Bool(options.animated), Bool(reduced), Bool(options.full), Bool(plain),
                    options.layer.map_or(Null, Input::Double), Bool(options.button), Bool(options.region),
                ];
                let result = plan(page, "modalLanding", &args)?;
                let stored = page.session().values().lookup(result, "stored").ok()? == Value::Bool(true);
                options.landing = stored;
                landing_plan = Some((result, animated, options.region_lands));
                change = stack.close(id, key, stored);
                changed = Some(id.window);
            }
        }
        [Text("landing"), id, List(destination)] => {
            let id = target(id)?;
            if stack.sheet(id).is_some_and(|s| s.phase == Phase::Closing && s.presentation.landing) {
                let result = plan(page, "modalLandingTarget", destination)?;
                let values = page.session().values();
                let target = values.text(values.lookup(result, "target").ok()?).ok()?;
                if target == "none" {
                    change = stack.cancel_landing(id);
                } else {
                    motion = "land";
                    landing_target = Some(target);
                }
            }
        }
        [Text("gone"), id, Bool(key)] => {
            let id = target(id)?;
            change = stack.gone(id, key);
            changed = Some(id.window);
        }
        [Text("focus"), Int(window), Null] => stack.clear_focus(window.try_into().ok()?),
        [Text("focus"), id, Null] => stack.focus(target(id)?, None),
        [Text("focus"), id, inside] => {
            let id = target(id)?;
            let inside = target(inside)?;
            if inside.window != id.window || stack.sheet(inside).is_none() {
                return None;
            }
            stack.focus(id, Some(inside));
        }
        [Text("handBack"), id, Bool(key)] => {
            let id = target(id)?;
            change.restore = stack.hand_back(id, key);
            changed = Some(id.window);
        }
        [Text("policy"), id, Bool(closable), Bool(accepts), Bool(cancels), Bool(loading)] => {
            stack.policy(target(id)?, closable, accepts, cancels, loading);
        }
        [Text("chrome"), id, Bool(full), Bool(blur), alpha, Bool(covers), Bool(hidden), Bool(appeared)] => {
            let id = target(id)?;
            if !stack.update_chrome(id, full, blur, number(alpha)?, covers, hidden, appeared) {
                return reply(&[]);
            }
            changed = Some(id.window);
        }
        [Text("chrome"), id, Bool(full), Bool(blur), alpha] => {
            stack.chrome(target(id)?, full, blur, number(alpha)?);
        }
        [Text("forget"), Int(window)] => stack.forget_window(window.try_into().ok()?),
        [Text("forget"), id] => stack.forget(target(id)?),
        [Text("top"), window, Bool(placed), List(redirects)] => {
            let top = stack.top_over(integer(window)?, placed, |id| {
                redirects.iter().any(|&value| target(value) == Some(id))
            }).map(identity);
            return reply(&[("top", optional(&top))]);
        }
        [Text("floating"), window, parent, view, Bool(shown)] => {
            stack.floating(integer(window)?, integer(parent)?, integer(view)?, shown)
        }
        [Text("state"), window, parent] => return state(stack, integer(window)?, Some(integer(parent)?), reply),
        [Text("held"), source] => return reply(&[("count", Int(stack.held(integer(source)?) as i64))]),
        [Text("key"), window, Text(event), Bool(composing)] => {
            let window = integer(window)?;
            let closing: Vec<_> = if event == "pointer" {
                stack.closing_press(window).map(identity).collect()
            } else {
                Vec::new()
            };
            let finish: Vec<_> = closing.iter().map(|id| List(id)).collect();
            let (recipient, fallback) = stack.recipient(window, event, composing);
            if let Some(s) = recipient.filter(|s| s.phase == Phase::Closing) {
                return reply(&[
                    ("finish", List(&finish)),
                    ("recipient", List(&identity(s.id))),
                    ("action", Text("ignore")),
                    ("consume", Bool(true)),
                ]);
            }
            return route(page, recipient, fallback, event, &finish);
        }
        [Text("route"), id, Text(event), List([Bool(close), Bool(accept), Bool(cancel), Bool(loading)])] => {
            let id = target(id)?;
            stack.policy(id, *close, *accept, *cancel, *loading);
            return route(page, stack.sheet(id), None, event, &[]);
        }
        [Text("route"), id, Text(event), facts, footer] => {
            let id = target(id)?;
            let given = |name| matches!(fact(footer, name), Some(Bool(true)));
            let closable = !matches!(fact(facts, "closable"), Some(Bool(false)));
            stack.policy(id, closable, !matches!(footer, Null), given("hasCancel"), given("loading"));
            return route(page, stack.sheet(id), None, event, &[]);
        }
        [Text("route"), id, Text(event)] => {
            return route(page, stack.sheet(target(id)?), None, event, &[]);
        }
        _ => return None,
    }
    let dimmed = change.dimmed.map(identity);
    let restore = change.restore.map(identity);
    let fields = [
        ("dimmed", optional(&dimmed)),
        ("restore", optional(&restore)),
        ("guardReturn", Bool(change.guard_return)),
        ("motion", Text(motion)),
        ("landing", landing_target.as_deref().map_or(Null, Text)),
        ("hide", change.hide.map_or(Null, |source| Int(source as i64))),
        ("release", change.released.map_or(Null, |source| Int(source as i64))),
        ("regionHold", change.region_hold.map_or(Null, Bool)),
    ];
    if let Some(window) = changed {
        return state(stack, window, None, |answer| {
            if let Some((plan, animated, region_lands)) = landing_plan {
                let closing = [
                    ("window", Record(answer)),
                    ("animated", Bool(animated)),
                    ("regionLands", Bool(region_lands)),
                ];
                with_plan(page, plan, &[&fields[..], &closing].concat())
            } else {
                reply(&[&fields[..], &[("window", Record(answer))]].concat())
            }
        });
    }
    reply(&fields)
}

fn input(page: &mut Page<'_>, s: &Sheet, event: &str) -> Option<(String, bool)> {
    let Bindings { closable, accepts, cancels, loading, .. } = s.bindings;
    let footer = Record(&[("loading", Bool(loading))]);
    let args = [
        Text(event),
        Bool(s.bindings.escape),
        Bool(s.bindings.pointer),
        Bool(s.phase == Phase::Closing),
        Bool(closable),
        Bool(accepts),
        Bool(cancels),
        footer,
    ];
    let result = plan(page, "modalInput", &args)?;
    let values = page.session().values();
    let action = values.text(values.lookup(result, "action").ok()?).ok()?;
    let consume = values.lookup(result, "consume").ok()? == Value::Bool(true);
    Some((action.to_string(), consume))
}

fn route(
    page: &mut Page<'_>,
    recipient: Option<&Sheet>,
    fallback: Option<Target>,
    event: &str,
    finish: &[Input<'_>],
) -> Option<Vec<u8>> {
    let Some(s) = recipient else { return reply(&[("finish", List(finish))]) };
    let (action, consume) = input(page, s, event)?;
    let fallback = fallback.filter(|_| action == "askReturn").map(identity);
    reply(&[
        ("finish", List(finish)),
        ("recipient", List(&identity(s.id))),
        ("action", Text(&action)),
        (
            "handBack",
            Bool(s.phase != Phase::Closing && matches!(event, "escape" | "background" | "cancel")),
        ),
        ("fallback", optional(&fallback)),
        ("consume", Bool(consume || fallback.is_some())),
    ])
}
