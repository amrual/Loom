use loom_compiler::PropKey;
use loom_runtime::model::{Node, PropertyValue, Value};

use crate::{
    page::{Fields, Page, Place, Refusal, Verdict},
    particles::{self, NUMBERS, STRINGS, SYMBOLS, Words, listed},
};

const RUN_SECONDS: u32 = 2;
const BODIES: u32 = 300;
const STEP_HZ: u32 = 120;
const CONTINUOUS_BODIES: u32 = 320;
const CONTINUOUS_STEP_HZ: u32 = 60;
const CONTAINERS: usize = 4;
const SPRITE_PIXELS: i64 = 256 * 256;
const SPRITE_FRAMES: usize = 64;
const EMITTERS: usize = 4;
const EMITTER_SECONDS: f64 = 0.5;
const EMITTER_LIFETIME: f64 = 2.0;
const EMITTER_PARTICLES: f64 = 300.0;

pub(crate) fn check(page: &Page) -> Verdict {
    physics(page)?;
    game(page)?;
    emitters(page)
}

fn containers<'a>(page: &'a Page<'a>) -> impl Iterator<Item = (usize, &'a Node)> {
    page.nodes().filter(|(_, node)| page.prop(node, PropKey::Physics).is_some())
}

pub(crate) fn expression_fields<'a>(
    page: &'a Page<'a>,
    expr: loom_runtime::model::ExprId,
) -> Option<Vec<(&'a str, Option<Value>)>> {
    let keys: Vec<_> = page.built_keys(expr)?.collect();
    let code = page.code(expr)?;
    let (loom_runtime::document::Instruction::Record(_), body) = code.split_last()? else {
        return None;
    };
    use loom_runtime::document::Instruction;
    let unknown = |keys: Vec<&'a str>| keys.into_iter().map(|key| (key, None)).collect();
    let merge_owned = |states: &mut [Option<Vec<Option<Value>>>],
                       target: usize,
                       pc: usize,
                       stack: Vec<Option<Value>>|
     -> bool {
        if target <= pc || target >= states.len() {
            return false;
        }
        match &mut states[target] {
            None => {
                states[target] = Some(stack);
                true
            }
            Some(existing) if existing.len() == stack.len() => {
                for (slot, incoming) in existing.iter_mut().zip(stack) {
                    if slot.is_some() && *slot != incoming {
                        *slot = None;
                    }
                }
                true
            }
            Some(_) => false,
        }
    };
    let merge = |states: &mut [Option<Vec<Option<Value>>>],
                 target: usize,
                 pc: usize,
                 stack: &[Option<Value>]|
     -> bool {
        if target <= pc || target >= states.len() {
            return false;
        }
        match &mut states[target] {
            None => {
                states[target] = Some(stack.to_vec());
                true
            }
            Some(existing) if existing.len() == stack.len() => {
                for (slot, incoming) in existing.iter_mut().zip(stack) {
                    if slot.is_some() && *slot != *incoming {
                        *slot = None;
                    }
                }
                true
            }
            Some(_) => false,
        }
    };
    let mut states = vec![None; body.len() + 1];
    states[0] = Some(Vec::new());
    for (pc, instruction) in body.iter().enumerate() {
        let Some(mut stack) = states[pc].take() else {
            continue;
        };
        let pop = |stack: &mut Vec<Option<Value>>, count: usize| {
            stack.truncate(stack.len().saturating_sub(count));
        };
        match instruction {
            Instruction::Push(value) => stack.push(Some(*value)),
            Instruction::Slot(_) | Instruction::Local(_) => stack.push(None),
            Instruction::Field(_) | Instruction::Unary(_) => {
                pop(&mut stack, 1);
                stack.push(None);
            }
            Instruction::Index | Instruction::Binary(_) => {
                pop(&mut stack, 2);
                stack.push(None);
            }
            Instruction::Call(_, count) | Instruction::Host(_, count) | Instruction::Apply(_, count) => {
                pop(&mut stack, usize::from(*count));
                stack.push(None);
            }
            Instruction::Concat(count) | Instruction::List(count) => {
                pop(&mut stack, *count as usize);
                stack.push(None);
            }
            Instruction::Record(range) => {
                pop(&mut stack, range.count as usize);
                stack.push(None);
            }
            Instruction::Store(_) => {
                stack.pop();
            }
            Instruction::Frame(_) => {}
            Instruction::Each(op, _, _) => {
                pop(&mut stack, if *op == 11 { 2 } else { 1 });
                stack.push(None);
            }
            Instruction::Jump(target) => {
                if !merge_owned(&mut states, *target as usize, pc, stack) {
                    return Some(unknown(keys));
                }
                continue;
            }
            Instruction::JumpIfFalse(target) => {
                stack.pop();
                if !merge(&mut states, *target as usize, pc, &stack) {
                    return Some(unknown(keys));
                }
            }
            Instruction::ShortCircuit(_, target) => {
                let value = stack.pop().unwrap_or(None);
                stack.push(value);
                if !merge(&mut states, *target as usize, pc, &stack) {
                    return Some(unknown(keys));
                }
                stack.pop();
            }
        }
        if !merge_owned(&mut states, pc + 1, pc, stack) {
            return Some(unknown(keys));
        }
    }
    let Some(stack) = states[body.len()].take() else {
        return Some(unknown(keys));
    };
    let start = stack.len().saturating_sub(keys.len());
    let skip = keys.len().saturating_sub(stack.len());
    Some(
        keys.into_iter()
            .enumerate()
            .map(|(index, key)| {
                let value = index.checked_sub(skip).and_then(|offset| stack.get(start + offset)).copied().flatten();
                (key, value)
            })
            .collect(),
    )
}

fn physics_values<'a>(page: &'a Page<'a>, node: &'a Node) -> impl Iterator<Item = PropertyValue> + 'a {
    page.props(node).filter_map(|(key, value)| (key == PropKey::Physics as u16).then_some(value))
}

fn literal_options<'a>(page: &'a Page<'a>, value: PropertyValue) -> Option<Vec<(&'a str, Option<Value>)>> {
    match value {
        PropertyValue::Constant(value) => {
            page.record(value).map(|fields| fields.iter().map(|(key, value)| (key, Some(value))).collect())
        }
        PropertyValue::Expression(expr) => expression_fields(page, expr),
        _ => None,
    }
}

fn keys<'a>(page: &'a Page<'a>, value: PropertyValue) -> Vec<&'a str> {
    match value {
        PropertyValue::Constant(value) => {
            page.record(value).map(|fields| fields.iter().map(|(key, _)| key).collect()).unwrap_or_default()
        }
        PropertyValue::Expression(expr) => page.built_keys(expr).map(Iterator::collect).unwrap_or_default(),
        _ => Vec::new(),
    }
}

fn is_continuous_value<'a>(page: &'a Page<'a>, value: PropertyValue) -> bool {
    match literal_options(page, value) {
        Some(fields) => fields
            .iter()
            .rfind(|(key, _)| loom_strings::equal(key, "continuous"))
            .and_then(|(_, flag)| *flag)
            .is_some_and(|flag| page.truthy(flag)),
        None => listed(&keys(page, value), "continuous"),
    }
}

fn is_continuous<'a>(page: &'a Page<'a>, node: &Node) -> bool {
    physics_values(page, node)
        .filter(|&value| !matches!(value, PropertyValue::Constant(Value::Null)))
        .last()
        .is_some_and(|value| is_continuous_value(page, value))
}

fn dynamic_physics_option(page: &Page, value: PropertyValue) -> Option<String> {
    let expr = match value {
        PropertyValue::Constant(_) => return None,
        PropertyValue::Expression(expr) => expr,
        PropertyValue::Binding(_) | PropertyValue::Action(_) => return Some("dynamic".to_owned()),
    };
    let Some(keys) = page.built_keys(expr) else { return Some("dynamic".to_owned()) };
    let limited = ["continuous", "maxBodies", "hz", "substeps", "camera", "world", "timeScale", "tickHz"];
    let Some(fields) = literal_options(page, value) else { return Some("dynamic".to_owned()) };
    for key in keys {
        if listed(&limited, key)
            && fields
                .iter()
                .rfind(|(field, _)| loom_strings::equal(field, key))
                .is_some_and(|(_, value)| value.is_none())
        {
            return Some(key.to_owned());
        }
    }
    None
}

fn physics(page: &Page) -> Verdict {
    let found: Vec<_> = containers(page).collect();
    if found.is_empty() {
        return Ok(());
    }
    if found.len() > CONTAINERS {
        return Err(Refusal::page(format!(
            "Use at most {CONTAINERS} Physics containers per add-on document; they share one cap of {CONTINUOUS_BODIES} bodies"
        )));
    }
    let repeated = page.repeated();
    if let Some(&(index, _)) = found.iter().find(|(index, _)| repeated[*index]) {
        return Err(Refusal::at(
            Place::Node(index),
            "Physics can't repeat inside for loops or lists; each container is its own simulation",
        ));
    }
    let mut any_continuous = false;
    for (index, node) in found {
        let refused = |reason: String| Err(Refusal::at(Place::Node(index), reason));
        for value in physics_values(page, node) {
            if let Some(key) = dynamic_physics_option(page, value) {
                return refused(format!(
                    "Add-on Physics option {key} must be a literal value; dynamic options are not allowed"
                ));
            }
            let continuous = is_continuous_value(page, value);
            if let Some(fields) = literal_options(page, value) {
                if fields
                    .iter()
                    .rfind(|(key, _)| loom_strings::equal(key, "continuous"))
                    .and_then(|(_, flag)| *flag)
                    .is_some_and(|flag| !matches!(flag, Value::Bool(_)))
                {
                    return refused("Physics(continuous:) takes true or false".into());
                }
                let above = |name, limit: u32| {
                    let number = fields
                        .iter()
                        .rfind(|(key, _)| loom_strings::equal(key, name))
                        .and_then(|(_, value)| value.and_then(|value| page.double(value)));
                    number.is_some_and(|n| !(n.is_finite() && n <= f64::from(limit)))
                };
                let bodies = if continuous { CONTINUOUS_BODIES } else { BODIES };
                if above("maxBodies", bodies) {
                    return refused(format!("Add-on Physics holds at most {bodies} bodies; lower maxBodies:"));
                }
                let hz = if continuous { CONTINUOUS_STEP_HZ } else { STEP_HZ };
                if above("hz", hz) {
                    let what = if continuous { "Continuous add-on" } else { "Add-on" };
                    return refused(format!("{what} Physics steps at most {hz} times a second; lower hz:"));
                }
                if above("substeps", 4) {
                    return refused("Add-on Physics uses at most 4 substeps".into());
                }
            }
            if continuous {
                continue;
            }
            let mut games: Vec<_> = keys(page, value)
                .into_iter()
                .filter(|key| listed(&["camera", "world", "timeScale", "tickHz"], key))
                .collect();
            games.sort_by(|a, b| loom_strings::order(a, b));
            if let Some(key) = games.first() {
                return refused(format!(
                    "Physics({key}:) belongs to games that run continuously; add continuous: true to the container (it runs continuously in pages, tabs and emptyChat panes) or remove {key}:"
                ));
            }
        }
        if is_continuous(page, node) {
            any_continuous = true;
        }
    }
    if !any_continuous {
        let handler = page.handlers().find(|name| listed(&["tick", "fixedTick"], name));
        if let Some(name) = handler {
            return Err(Refusal::page(format!(
                "on {name} is a continuous game loop; add-on Physics runs one-shot effects of at most {RUN_SECONDS} s started by a click, key or command unless a container is Physics(continuous: true), which runs in pages, tabs and emptyChat panes"
            )));
        }
    }
    Ok(())
}

fn drawn<'a>(page: &'a Page<'a>, value: PropertyValue) -> Option<Vec<(&'a str, Option<Value>)>> {
    match value {
        PropertyValue::Constant(value) => {
            Some(page.record(value)?.iter().map(|(key, value)| (key, Some(value))).collect())
        }
        PropertyValue::Expression(expr) => expression_fields(page, expr),
        _ => None,
    }
}

fn game(page: &Page) -> Verdict {
    let games: Vec<_> = page
        .nodes()
        .flat_map(|(index, node)| {
            page.props(node)
                .filter_map(move |(key, value)| (key == PropKey::Game as u16).then_some((index, value)))
        })
        .collect();
    let Some(&(first, _)) = games.first() else { return Ok(()) };
    if !containers(page).any(|(_, node)| is_continuous(page, node)) {
        return Err(Refusal::at(
            Place::Node(first),
            "Sprite runs on a continuous game clock; put it in a Physics(continuous: true) container (pages, tabs and emptyChat panes)",
        ));
    }
    let tilemap_reason =
        "Tilemap is one of the unsupported views in add-ons; draw the ground with views and static bodies";
    let no_sheet_reason = "Add-on sprites name a spritesheet declaration: Sprite(\"hero\")";
    let pixels_reason = format!(
        "Add-on sprites draw pixels art declared in the document, at most {SPRITE_PIXELS} pixels per sheet; image atlases aren't available"
    );
    let frames_reason = format!("Add-on sprite sheets play at most {SPRITE_FRAMES} frames over all their clips");
    let check_sheet = |pixels: Option<Fields<'_>>, clips: Option<&[Value]>, refused: &dyn Fn(String) -> Verdict| {
        let side = |name| pixels.and_then(|art| art.get(name)).and_then(|value| page.int(value));
        let fits = matches!(
            (side("w"), side("h")),
            (Some(w), Some(h)) if w > 0 && h > 0 && w.saturating_mul(h) <= SPRITE_PIXELS
        );
        if !fits {
            return refused(pixels_reason.clone());
        }
        let frames: usize = clips
            .unwrap_or_default()
            .iter()
            .filter_map(|&clip| {
                let clip = page.list(clip)?;
                Some(page.list(*clip.get(1)?)?.len())
            })
            .sum();
        if frames > SPRITE_FRAMES {
            return refused(frames_reason.clone());
        }
        Ok(())
    };
    let is_tilemap_record = |record: Fields<'_>| {
        record.has("layers")
            || record.has("tilesets")
            || record.get("kind").and_then(|kind| page.text(kind)) == Some("tilemap")
    };
    for (index, prop) in games {
        let refused = |reason: String| Err(Refusal::at(Place::Node(index), reason));
        let Some(fields) = drawn(page, prop) else {
            return refused(no_sheet_reason.into());
        };
        if fields.iter().any(|(key, value)| {
            loom_strings::equal(key, "layers")
                || loom_strings::equal(key, "tilesets")
                || loom_strings::equal(key, "map")
                || (loom_strings::equal(key, "kind") && value.and_then(|v| page.text(v)) == Some("tilemap"))
        }) {
            return refused(tilemap_reason.into());
        }
        let sheets: Vec<_> = fields.iter().filter(|(key, _)| loom_strings::equal(key, "sheet")).collect();
        if !sheets.is_empty() {
            for &(_, value) in &sheets {
                let Some(sheet) = value.and_then(|value| page.record(value)) else {
                    return refused(no_sheet_reason.into());
                };
                if is_tilemap_record(sheet) {
                    return refused(tilemap_reason.into());
                }
                let pixels = sheet.get("pixels").and_then(|art| page.record(art));
                let clips = sheet.get("clips").and_then(|clips| page.list(clips));
                check_sheet(pixels, clips, &refused)?;
            }
            continue;
        }
        let has_key = |name| fields.iter().any(|(key, _)| loom_strings::equal(key, name));
        if !has_key("clips") || !has_key("fw") {
            return refused(no_sheet_reason.into());
        }
        let pixels = fields
            .iter()
            .filter(|(key, _)| loom_strings::equal(key, "pixels"))
            .map(|(_, value)| value.and_then(|value| page.record(value)))
            .collect::<Vec<_>>();
        if pixels.is_empty() {
            return refused(pixels_reason.clone());
        }
        let clip_fields = fields
            .iter()
            .filter(|(key, _)| loom_strings::equal(key, "clips"))
            .map(|(_, value)| *value)
            .collect::<Vec<_>>();
        for pixel in pixels {
            if clip_fields.iter().any(Option::is_none) {
                return refused(frames_reason.clone());
            }
            for &clip_value in &clip_fields {
                let clips = clip_value.and_then(|value| page.list(value));
                check_sheet(pixel, clips, &refused)?;
            }
        }
    }
    Ok(())
}

fn emitters(page: &Page) -> Verdict {
    let words = Words {
        literal: "Add-on particles take literal options such as Particles(birthRate: 300, lifetime: 0.8, duration: 0.3, color: \"secondary\"); fire one again by showing it with if",
        symbols: "Add-on particles draw a soft dot or one of the SF Symbols ",
    };
    let mut found = Vec::new();
    let mut burst = 0.0;
    for (index, node) in page.nodes() {
        let Some(emitter) = particles::emitter(page, index, node, &words)? else { continue };
        found.push(emitter.index);
        let mut last = None;
        for fields in emitter.fields {
            last = Some(load(page, Some(fields), None).map_err(|reason| Refusal::at(Place::Node(index), reason))?);
        }
        burst += match last {
            Some(value) => value,
            None => load(page, None, None).map_err(|reason| Refusal::at(Place::Node(index), reason))?,
        };
    }
    if found.is_empty() {
        return Ok(());
    }
    if found.len() > EMITTERS {
        return Err(Refusal::page(format!("Add-ons use at most {EMITTERS} particle emitters per document")));
    }
    if burst > EMITTER_PARTICLES + 0.5 {
        return Err(Refusal::page(format!(
            "Add-on particles would emit about {} in one burst; the limit is {EMITTER_PARTICLES} (birthRate × duration summed over cells). Lower birthRate or duration",
            burst.round()
        )));
    }
    let repeated = page.repeated();
    if let Some(&index) = found.iter().find(|&&index| repeated[index]) {
        return Err(Refusal::at(
            Place::Node(index),
            "Add-on particle emitters can't repeat inside for loops or lists; use cells for several kinds of particles",
        ));
    }
    Ok(())
}

fn maximum(name: &str) -> f64 {
    [
        ("birthRate", EMITTER_PARTICLES / 0.05),
        ("duration", EMITTER_SECONDS),
        ("size", 48.0),
        ("scale", 4.0),
        ("scaleRange", 4.0),
    ]
    .into_iter()
    .find(|(known, _)| loom_strings::equal(known, name))
    .map_or(1000.0, |(_, maximum)| maximum)
}

fn load(page: &Page, fields: Option<Fields>, inherited: Option<Fields>) -> Result<f64, String> {
    for (key, value) in fields.into_iter().flat_map(Fields::iter) {
        if loom_strings::equal(key, "cells") {
            let count = page.list(value).map_or(0, <[Value]>::len);
            if inherited.is_some() || !(1..=EMITTERS).contains(&count) {
                return Err(format!(
                    "Add-on particles take 1–{EMITTERS} cells, each a record of particle options without cells"
                ));
            }
        } else if loom_strings::equal(key, "image") {
            if !particles::image(page, value) {
                return Err(format!("Add-on particle image must be one of the SF Symbols {}", SYMBOLS.join(", ")));
            }
        } else if listed(STRINGS, key) {
            if !matches!(value, Value::String(_) | Value::Record(_)) {
                return Err(format!("Add-on particle option {key} takes a string"));
            }
        } else if listed(NUMBERS, key) {
            let maximum = maximum(key);
            if !page.double(value).is_some_and(|number| number.abs() <= maximum) {
                return Err(format!("Add-on particle option {key} must be a number of at most {maximum}"));
            }
        } else {
            return Err(format!("Add-on particles don't support {key}"));
        }
    }
    let number = |name, fallback| particles::number(page, fields, inherited, name, fallback);
    if number("lifetime", 2.0).max(0.0) + number("lifetimeRange", 0.0).max(0.0) > EMITTER_LIFETIME + 0.0001 {
        return Err(format!(
            "Add-on particles live at most {EMITTER_LIFETIME} s: lifetime + lifetimeRange <= {EMITTER_LIFETIME}"
        ));
    }
    let seconds = number("duration", EMITTER_SECONDS).max(0.0);
    if let Some(cells) = fields.and_then(|f| f.get("cells")).and_then(|cells| page.list(cells)) {
        let mut total = 0.0;
        for &cell in cells {
            let Some(record) = page.record(cell) else {
                return Err("Each add-on particle cell is a record of particle options".into());
            };
            total += load(page, Some(record), fields)?;
        }
        return Ok(total);
    }
    Ok(number("birthRate", 10.0).max(0.0) * seconds)
}
