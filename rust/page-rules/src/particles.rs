use loom_compiler::{NodeKind, PropKey};
use loom_runtime::model::{Node, PropertyValue, Value};

use crate::page::{Fields, Page, Place, Refusal};

pub(crate) const SYMBOLS: &[&str] = &[
    "balloon.fill",
    "bolt.fill",
    "circle",
    "circle.fill",
    "cloud.fill",
    "diamond.fill",
    "drop",
    "drop.fill",
    "flame.fill",
    "gift.fill",
    "heart",
    "heart.fill",
    "leaf",
    "leaf.fill",
    "moon.fill",
    "music.note",
    "music.quarternote.3",
    "seal.fill",
    "snowflake",
    "sparkle",
    "sparkles",
    "star",
    "star.fill",
    "suit.heart.fill",
    "sun.max.fill",
];
pub(crate) const STRINGS: &[&str] = &["color", "image", "shape", "mode", "renderMode"];
pub(crate) const NUMBERS: &[&str] = &[
    "birthRate",
    "lifetime",
    "lifetimeRange",
    "velocity",
    "velocityRange",
    "direction",
    "emissionRange",
    "spin",
    "spinRange",
    "scale",
    "scaleRange",
    "scaleSpeed",
    "alphaSpeed",
    "alphaRange",
    "xAcceleration",
    "yAcceleration",
    "colorRange",
    "size",
    "x",
    "y",
    "width",
    "height",
    "duration",
];

pub(crate) fn listed(list: &[&str], name: &str) -> bool {
    list.iter().any(|known| loom_strings::equal(known, name))
}

pub(crate) struct Emitter<'p> {
    pub(crate) index: usize,
    pub(crate) fields: Vec<Fields<'p>>,
}

pub(crate) struct Words {
    pub(crate) literal: &'static str,
    pub(crate) symbols: &'static str,
}

pub(crate) fn emitter<'a>(
    page: &'a Page<'a>,
    index: usize,
    node: &Node,
    words: &Words,
) -> Result<Option<Emitter<'a>>, Refusal> {
    let specs: Vec<_> = page
        .props(node)
        .filter_map(|(key, value)| (key == PropKey::Particles as u16).then_some(value))
        .collect();
    let draws = Page::is(node, NodeKind::Particles);
    if !draws && specs.is_empty() {
        return Ok(None);
    }
    let refused = |reason: String| Refusal::at(Place::Node(index), reason);
    let mut fields = Vec::with_capacity(specs.len());
    for spec in specs {
        let record = match spec {
            PropertyValue::Constant(value) => page.record(value),
            _ => None,
        };
        fields.push(record.ok_or_else(|| refused(words.literal.into()))?);
    }
    if draws
        && let Some(image) = page
            .props(node)
            .filter_map(|(key, value)| {
                (key == PropKey::Image as u16 && !matches!(value, PropertyValue::Action(_))).then_some(value)
            })
            .last()
    {
        let name = match image {
            PropertyValue::Constant(value) => page.text(value),
            _ => None,
        };
        if !name.is_some_and(|name| name.is_empty() || listed(SYMBOLS, name)) {
            return Err(refused(format!("{}{}", words.symbols, SYMBOLS.join(", "))));
        }
    }
    Ok(Some(Emitter { index, fields }))
}

pub(crate) fn number(page: &Page, fields: Option<Fields>, inherited: Option<Fields>, name: &str, fallback: f64) -> f64 {
    let read = |fields: Option<Fields>| fields.and_then(|f| f.get(name)).and_then(|value| page.double(value));
    read(fields).or_else(|| read(inherited)).unwrap_or(fallback)
}

pub(crate) fn image<'p>(page: &'p Page<'p>, value: Value) -> bool {
    page.text(value).is_some_and(|name| listed(SYMBOLS, name))
}
