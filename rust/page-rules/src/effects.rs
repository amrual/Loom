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

fn options<'a>(page: &'a Page<'a>, node: &Node) -> Option<Fields<'a>> {
    match page.prop(node, PropKey::Physics)? {
        PropertyValue::Constant(value) => page.record(value),
        _ => None,
    }
}

fn keys<'a>(page: &'a Page<'a>, node: &Node) -> Vec<&'a str> {
    match page.prop(node, PropKey::Physics) {
        Some(PropertyValue::Constant(value)) => {
            page.record(value).map(|fields| fields.iter().map(|(key, _)| key).collect()).unwrap_or_default()
        }
        Some(PropertyValue::Expression(expr)) => page.built_keys(expr).map(Iterator::collect).unwrap_or_default(),
        _ => Vec::new(),
    }
}

fn is_continuous<'a>(page: &'a Page<'a>, node: &Node) -> bool {
    match options(page, node) {
        Some(fields) => fields.get("continuous").is_some_and(|flag| page.truthy(flag)),
        None => listed(&keys(page, node), "continuous"),
    }
}

fn dynamic_physics_option(page: &Page, node: &Node) -> Option<String> {
    let PropertyValue::Expression(expr) = page.prop(node, PropKey::Physics)? else { return None };
    let Some(keys) = page.built_keys(expr) else { return Some("dynamic".to_owned()) };
    let limited = ["continuous", "maxBodies", "hz", "substeps", "camera", "world", "timeScale", "tickHz"];
    keys.find(|key| listed(&limited, key)).map(str::to_owned)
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
        if let Some(key) = dynamic_physics_option(page, node) {
            return refused(format!(
                "Add-on Physics option {key} must be a literal value; dynamic options are not allowed"
            ));
        }
        let continuous = is_continuous(page, node);
        if let Some(fields) = options(page, node) {
            if fields.get("continuous").is_some_and(|flag| !matches!(flag, Value::Bool(_))) {
                return refused("Physics(continuous:) takes true or false".into());
            }
            let above = |name, limit: u32| {
                let number = fields.get(name).and_then(|value| page.double(value));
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
            any_continuous = true;
            continue;
        }
        let mut games: Vec<_> = keys(page, node)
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

fn drawn<'a>(page: &'a Page<'a>, value: PropertyValue) -> Vec<Value> {
    match value {
        PropertyValue::Constant(value) => vec![value],
        PropertyValue::Expression(expr) => page.pushed(expr).collect(),
        _ => Vec::new(),
    }
}

fn game(page: &Page) -> Verdict {
    let games: Vec<_> =
        page.nodes().filter_map(|(index, node)| page.prop(node, PropKey::Game).map(|value| (index, value))).collect();
    let Some(&(first, _)) = games.first() else { return Ok(()) };
    if !containers(page).any(|(_, node)| is_continuous(page, node)) {
        return Err(Refusal::at(
            Place::Node(first),
            "Sprite runs on a continuous game clock; put it in a Physics(continuous: true) container (pages, tabs and emptyChat panes)",
        ));
    }
    for (index, prop) in games {
        let refused = |reason: String| Err(Refusal::at(Place::Node(index), reason));
        let mut sheet = None;
        for value in drawn(page, prop) {
            let Some(record) = page.record(value) else { continue };
            if record.has("layers")
                || record.has("tilesets")
                || record.get("kind").and_then(|kind| page.text(kind)) == Some("tilemap")
            {
                return refused(
                    "Tilemap is one of the unsupported views in add-ons; draw the ground with views and static bodies"
                        .into(),
                );
            }
            if record.has("clips") && record.has("fw") {
                sheet = Some(record);
            }
            if let Some(inner) = record.get("sheet").and_then(|inner| page.record(inner)) {
                sheet = Some(inner);
            }
        }
        let Some(sheet) = sheet else {
            return refused("Add-on sprites name a spritesheet declaration: Sprite(\"hero\")".into());
        };
        let art = sheet.get("pixels").and_then(|art| page.record(art));
        let side = |name| art.and_then(|art| art.get(name)).and_then(|value| page.int(value));
        let fits = matches!((side("w"), side("h")), (Some(w), Some(h)) if w.saturating_mul(h) <= SPRITE_PIXELS);
        if !fits {
            return refused(format!(
                "Add-on sprites draw pixels art declared in the document, at most {SPRITE_PIXELS} pixels per sheet; image atlases aren't available"
            ));
        }
        let clips = sheet.get("clips").and_then(|clips| page.list(clips)).unwrap_or_default();
        let frames: usize = clips
            .iter()
            .filter_map(|&clip| {
                let clip = page.list(clip)?;
                Some(page.list(*clip.get(1)?)?.len())
            })
            .sum();
        if frames > SPRITE_FRAMES {
            return refused(format!("Add-on sprite sheets play at most {SPRITE_FRAMES} frames over all their clips"));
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
        burst += load(page, emitter.fields, None).map_err(|reason| Refusal::at(Place::Node(index), reason))?;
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
