use loom_compiler::{NodeKind, PropKey};
use loom_runtime::model::{PropertyValue, Value as Held};

use crate::{
    page::{Fields as Record, Page, Refusal as Broken, Verdict},
    particles::{SYMBOLS, listed},
};

pub(crate) fn check<'p>(page: &'p Page<'p>) -> Verdict {
    let repeated = page.repeated();
    let (mut shaders, mut scenes, mut emitters, mut live, mut any_repeated) = (0, 0, 0, 0., false);
    for (index, node) in page.nodes() {
        scenes += usize::from(Page::is(node, NodeKind::Scene3D));
        shaders += usize::from(page.prop(node, PropKey::Shader).is_some());
        let draws = Page::is(node, NodeKind::Particles);
        let mut specs = Vec::new();
        let mut images = Vec::new();
        for (key, value) in page.props(node) {
            if key == PropKey::Particles as u16 {
                specs.push(value);
            } else if draws && key == PropKey::Image as u16 {
                images.push(value);
            }
        }
        if !draws && specs.is_empty() {
            continue;
        }
        emitters += 1;
        any_repeated |= repeated[index];
        let mut records = Vec::with_capacity(specs.len());
        for spec in specs {
            let record = match spec {
                PropertyValue::Constant(value) => page.record(value),
                _ => None,
            };
            records.push(record.ok_or_else(|| fail(Refusal::Literal))?);
        }
        for image in images {
            let text = match image {
                PropertyValue::Constant(value) => page.text(value),
                _ => None,
            };
            if !text.is_some_and(|s| s.is_empty() || listed(SYMBOLS, s)) {
                return Err(fail(Refusal::Image));
            }
        }
        let mut node_live = 0.;
        if records.is_empty() {
            node_live = load(&[]).map_err(fail)?;
        } else {
            for record in records {
                node_live = node_live.max(check_spec(page, record)?);
            }
        }
        live += node_live;
    }
    let refusal = if emitters > 4 {
        Refusal::Emitters
    } else if live > 500. {
        Refusal::Particles(live.round() as u32)
    } else if shaders > 2 {
        Refusal::Shaders
    } else if scenes > 1 {
        Refusal::Scenes
    } else if any_repeated {
        Refusal::Repeated
    } else {
        return Ok(());
    };
    Err(fail(refusal))
}

fn check_spec<'p>(page: &'p Page<'p>, record: Record<'p>) -> Result<f64, Broken> {
    let list = record.get("cells").and_then(|cells| page.list(cells));
    let cells: Vec<Option<Vec<_>>> =
        list.unwrap_or_default().iter().map(|&cell| page.record(cell).map(|cell| plain(page, cell))).collect();
    let borrowed: Vec<Option<Fields>> = cells.iter().map(|cell| cell.as_deref()).collect();
    let fields: Vec<_> = record
        .iter()
        .map(|(key, value)| match page.list(value) {
            Some(_) if key == "cells" => (key, Value::Cells(&borrowed)),
            _ => (key, read(page, value)),
        })
        .collect();
    load(&fields).map_err(fail)
}

fn fail(refusal: Refusal) -> Broken {
    let over_budget = matches!(
        refusal,
        Refusal::Number(..) | Refusal::Emitters | Refusal::Particles(_) | Refusal::Shaders | Refusal::Scenes | Refusal::Repeated
    );
    Broken { over_budget, ..Broken::page(reason(refusal)) }
}

fn read<'p>(page: &'p Page<'p>, value: Held) -> Value<'p> {
    match value {
        Held::Int(_) | Held::Double(_) | Held::Bool(_) => page.double(value).map_or(Value::Other, Value::Number),
        Held::String(_) => page.text(value).map_or(Value::Other, |text| Value::Text(text, page.double(value))),
        Held::Record(_) => Value::Record,
        _ => Value::Other,
    }
}

fn plain<'p>(page: &'p Page<'p>, record: Record<'p>) -> Vec<(&'p str, Value<'p>)> {
    record.iter().map(|(key, value)| (key, read(page, value))).collect()
}

fn reason(refusal: Refusal) -> String {
    match refusal {
        Refusal::Literal => "Overlay particles take literal options such as Particles(birthRate: 12, lifetime: 10, color: \"#ffffff\"); switch emitters on and off with if".into(),
        Refusal::Image => format!("Overlay particles draw a soft dot or one of the SF Symbols {}", SYMBOLS.join(", ")),
        Refusal::Cells => "Overlay particles take 1–4 cells, each a record of particle options without cells".into(),
        Refusal::Cell => "Each overlay particle cell is a record of particle options".into(),
        Refusal::Symbol => format!("Overlay particle image must be one of the SF Symbols {}", SYMBOLS.join(", ")),
        Refusal::Text(key) => format!("Overlay particle option {key} takes a string"),
        Refusal::Number(key, max) => format!("Overlay particle option {key} must be a number of at most {max}"),
        Refusal::Unsupported(key) => format!("Overlay particles don't support {key}"),
        Refusal::Malformed => "Overlay particles name an option twice".into(),
        Refusal::Emitters => "Overlays use at most 4 particle emitters".into(),
        Refusal::Particles(live) => format!(
            "Overlay particles would keep about {live} alive at once; the limit is 500. Lower birthRate or lifetime"
        ),
        Refusal::Shaders => "Overlays use at most 2 views with .shader".into(),
        Refusal::Scenes => "Overlays use at most 1 Scene3D".into(),
        Refusal::Repeated => {
            "Overlay particle emitters can't repeat inside for loops or lists; use cells for several kinds of particles".into()
        }
    }
}

type Fields<'a> = &'a [(&'a str, Value<'a>)];

enum Value<'a> {
    Number(f64),
    Text(&'a str, Option<f64>),
    Record,
    Cells(&'a [Option<Fields<'a>>]),
    Other,
}

enum Refusal<'a> {
    Literal,
    Image,
    Cells,
    Cell,
    Symbol,
    Text(&'a str),
    Number(&'a str, u16),
    Unsupported(&'a str),
    Malformed,
    Emitters,
    Particles(u32),
    Shaders,
    Scenes,
    Repeated,
}

#[derive(Clone, Copy)]
struct Rates {
    birth: f64,
    lifetime: f64,
    range: f64,
}

fn load<'a>(fields: Fields<'a>) -> Result<f64, Refusal<'a>> {
    options(fields, None)
}

fn options<'a>(fields: Fields<'a>, inherited: Option<Rates>) -> Result<f64, Refusal<'a>> {
    let mut rates = inherited.unwrap_or(Rates { birth: 10., lifetime: 2., range: 0. });
    let mut cells = None;
    for (i, &(key, ref value)) in fields.iter().enumerate() {
        if fields[..i].iter().any(|&(k, _)| k == key) {
            return Err(Refusal::Malformed);
        }
        match key {
            "cells" => match value {
                Value::Cells(list) if (1..=4).contains(&list.len()) => cells = Some(*list),
                _ => return Err(Refusal::Cells),
            },
            "image" => {
                if !matches!(value, Value::Text(name, _) if listed(SYMBOLS, name)) {
                    return Err(Refusal::Symbol);
                }
            }
            "color" | "shape" | "mode" | "renderMode" => {
                if !matches!(value, Value::Text(..) | Value::Record) {
                    return Err(Refusal::Text(key));
                }
            }
            _ => {
                let max = match key {
                    "birthRate" => 60,
                    "lifetime" => 12,
                    "lifetimeRange" | "scale" | "scaleRange" => 4,
                    "size" => 48,
                    "velocity" | "velocityRange" | "direction" | "emissionRange" | "spin" | "spinRange"
                    | "scaleSpeed" | "alphaSpeed" | "alphaRange" | "xAcceleration" | "yAcceleration" | "colorRange"
                    | "x" | "y" | "width" | "height" => 1000,
                    _ => return Err(Refusal::Unsupported(key)),
                };
                let n = match value {
                    Value::Number(n) | Value::Text(_, Some(n)) if n.abs() <= f64::from(max) => *n,
                    _ => return Err(Refusal::Number(key, max)),
                };
                match key {
                    "birthRate" => rates.birth = n,
                    "lifetime" => rates.lifetime = n,
                    "lifetimeRange" => rates.range = n,
                    _ => {}
                }
            }
        }
    }
    if let Some(cells) = cells {
        let mut total = 0.;
        for cell in cells {
            total += options(cell.ok_or(Refusal::Cell)?, Some(rates))?;
        }
        Ok(total)
    } else {
        let birth = if rates.birth < 0. { 0. } else { rates.birth };
        Ok(birth * (rates.lifetime + rates.range.max(0.)).max(0.01))
    }
}
