use loom_compiler::{NodeKind, PropKey};
use loom_runtime::{
    document::ActionOp,
    model::{Node, PropertyValue, TableRange, Value},
};

use crate::{
    libraries,
    page::{Fields, Page, Place, Refusal, Verdict},
    views::Profile,
};

const COMPILED_BYTES: usize = 512 << 10;
const BUDGET: &str =
    "Widget exceeds 1024 views, 4096 expressions, 512 actions, 128 slots, 12 sources or 512 KiB compiled";
const UNSUPPORTED: &str = "Widget uses an unsupported view, effect or asset. Use procedural game art and SF Symbols.";

pub(crate) fn check(page: &Page) -> Verdict {
    libraries::widget(page)?;
    budget(page)?;
    Profile::Widget.views(page)?;
    Profile::Widget.surfaces(page)?;
    assets(page)?;
    effects(page)?;
    actions(page)
}

fn budget(page: &Page) -> Verdict {
    let document = &page.document;
    let fits = page.fits_value_budget(512 * 1024)
        && document.tree.nodes.len() <= 1024
        && document.program.expressions.len() <= 4096
        && document.program.actions.len() <= 512
        && document.slots.len() <= 128
        && document.sources.len() <= 12
        && page.bytes <= COMPILED_BYTES;
    if fits { Ok(()) } else { Err(Refusal::page(BUDGET)) }
}

fn assets(page: &Page) -> Verdict {
    if !page.document.vectors().is_empty() {
        return Err(Refusal::page(UNSUPPORTED));
    }
    for (index, node) in page.nodes() {
        if !page.props(node).all(|(key, value)| admits(page, node, key, value)) {
            return Err(Refusal::at(Place::Node(index), UNSUPPORTED));
        }
    }
    Ok(())
}

fn admits<'a>(page: &'a Page<'a>, node: &Node, key: u16, value: PropertyValue) -> bool {
    if key == PropKey::Game as u16 {
        return admits_game_art(page, value);
    }
    if key == PropKey::Particles as u16 {
        let PropertyValue::Constant(value) = value else { return false };
        return page.record(value).is_some_and(|fields| admits_particles(page, fields));
    }
    if key == PropKey::Image as u16 {
        return !Page::is(node, NodeKind::Particles);
    }
    if key == PropKey::Node3d as u16 {
        return match value {
            PropertyValue::Constant(value) => page.record(value).is_some_and(|fields| {
                !fields.has("asset") && fields.get("kind").and_then(|kind| page.text(kind)) != Some("model")
            }),
            PropertyValue::Expression(expr) => {
                if page.built_keys(expr).is_none() || page.builds(expr, "asset") {
                    return false;
                }
                let literal_model = crate::effects::expression_fields(page, expr).is_some_and(|fields| {
                    fields.into_iter().any(|(key, value)| {
                        loom_strings::equal(key, "kind")
                            && value
                                .and_then(|value| page.text(value))
                                .is_some_and(|text| loom_strings::equal(text, "model"))
                    })
                });
                !literal_model
            }
            _ => false,
        };
    }
    true
}

fn admits_particles(page: &Page, fields: Fields) -> bool {
    !["engine", "file", "image", "cells"].iter().any(|name| fields.has(name))
        && fields.iter().all(|(key, value)| {
            let maximum = [("size", 32.0), ("lifetime", 5.0), ("lifetimeRange", 2.0), ("birthRate", 100.0)]
                .into_iter()
                .find(|(name, _)| loom_strings::equal(key, name))
                .map(|(_, maximum)| maximum);
            match page.double(value) {
                Some(number) => number.abs() <= maximum.unwrap_or(1000.0),
                None => maximum.is_none(),
            }
        })
}

fn asset<'a>(page: &'a Page<'a>, name: &str, value: PropertyValue) -> Option<Fields<'a>> {
    let (kind, other) = if name == "sheet" { ("sprite", "map") } else { ("tilemap", "sheet") };
    match value {
        PropertyValue::Constant(value) => {
            let fields = page.record(value)?;
            if fields.get("kind").and_then(|k| page.text(k)) != Some(kind) || fields.has(other) {
                return None;
            }
            page.record(fields.get(name)?)
        }
        PropertyValue::Expression(expr) => {
            let fields = crate::effects::expression_fields(page, expr)?;
            let same = |entry: Option<&(&str, Option<Value>)>, expected: &str| {
                entry.is_some_and(|(key, _)| loom_strings::equal(key, expected))
            };
            if !same(fields.first(), "kind")
                || !same(fields.last(), name)
                || fields.iter().any(|(key, _)| loom_strings::equal(key, other))
                || fields.iter().filter(|(key, _)| loom_strings::equal(key, "kind")).count() != 1
            {
                return None;
            }
            let effective_kind = fields.first()?.1?;
            if page.text(effective_kind) != Some(kind) {
                return None;
            }
            page.record(fields.last()?.1?)
        }
        _ => None,
    }
}

fn admits_game_art<'a>(page: &'a Page<'a>, value: PropertyValue) -> bool {
    let has_pixels = |fields: Fields| fields.get("pixels").and_then(|pixels| page.record(pixels)).is_some();
    if asset(page, "sheet", value).is_some_and(has_pixels) {
        return true;
    }
    let Some(map) = asset(page, "map", value) else { return false };
    let number = |name: &str| map.get(name).and_then(|value| page.int(value));
    let (Some(w), Some(h)) = (number("w"), number("h")) else { return false };
    let tile = |name: &str| (1..=16).contains(&number(name).unwrap_or(0));
    let list = |name: &str| map.get(name).and_then(|value| page.list(value));
    if !(1..=8192).contains(&w) || !(1..=8192 / w).contains(&h) || !tile("tw") || !tile("th") {
        return false;
    }
    let (Some(sets), Some(layers)) = (list("tilesets"), list("layers")) else { return false };
    !sets.is_empty() && layers.len() <= 4 && sets.iter().all(|&set| page.record(set).is_some_and(has_pixels))
}

fn effects(page: &Page) -> Verdict {
    let emitters: Vec<_> = page
        .nodes()
        .filter(|(_, node)| Page::is(node, NodeKind::Particles) || page.prop(node, PropKey::Particles).is_some())
        .map(|(index, _)| index)
        .collect();
    let maps: Vec<_> = page
        .nodes()
        .filter(|(_, node)| {
            page.props(node).any(|(key, value)| key == PropKey::Game as u16 && asset(page, "map", value).is_some())
        })
        .map(|(index, _)| index)
        .collect();
    if emitters.is_empty() && maps.is_empty() {
        return Ok(());
    }
    let repeated = page.repeated();
    if emitters.len() <= 4 && maps.len() <= 1 && !emitters.iter().chain(&maps).any(|&index| repeated[index]) {
        Ok(())
    } else {
        Err(Refusal::page("Use at most four procedural emitters and one tilemap, outside loops"))
    }
}

fn actions(page: &Page) -> Verdict {
    fn bounded(all: &[ActionOp], range: TableRange) -> bool {
        range.count <= 128
            && range.slice(all).is_some_and(|ops| {
                ops.iter().all(|op| match *op {
                    ActionOp::Animate(_, body) | ActionOp::Timer(_, _, _, _, body) => bounded(all, body),
                    ActionOp::If(_, yes, no) => bounded(all, yes) && bounded(all, no),
                    _ => true,
                })
            })
    }
    let program = &page.document.program;
    match program.actions.iter().position(|action| !bounded(&program.operations, action.ops)) {
        Some(index) => Err(Refusal::at(Place::Action(index), "Widget action exceeds 128 operations")),
        None => Ok(()),
    }
}
