//! A screen of a skin: passive layout, checked in the order `LoomSkinPackage.permits` checks it.

use loom_compiler::{NodeKind, PropKey};
use loom_runtime::{
    document::{ActionOp, Document},
    model::PropertyValue,
};

use crate::{
    page::{Page, Place, Refusal, Verdict},
    views::Profile,
};

const INPUTS: [NodeKind; 6] = [
    NodeKind::TextField,
    NodeKind::SearchField,
    NodeKind::TokenField,
    NodeKind::CodeField,
    NodeKind::ColorPicker,
    NodeKind::TimePicker,
];
/// What an added screen may call. A screen that replaces one of the app's calls nothing.
const FUNCTIONS: [&str; 6] =
    ["skin.account", "skin.open", "skin.switchAccount", "skin.night", "skin.status", "skin.show"];
const STATUS: &str = "skin.status";

fn refuse(reason: &str) -> Verdict {
    Err(Refusal::page(reason))
}

/// An added screen shows the account's status with `Media("skin.status")`, which counts as a picture.
/// Every other `Media` is refused.
fn status_pictures(page: &Page) -> Result<Vec<usize>, Refusal> {
    let media = page.nodes().filter(|(_, node)| Page::is(node, NodeKind::Media));
    media
        .map(|(index, node)| {
            let mut images = page
                .props(node)
                .filter_map(|(key, value)| (key == PropKey::Image as u16).then_some(value));
            let is_status = |value| matches!(value, PropertyValue::Constant(value) if page.text(value) == Some(STATUS));
            if images.next().is_some_and(is_status) && images.all(is_status) {
                Ok(index)
            } else {
                Err(Refusal::at(Place::Node(index), "A skin screen shows media only as skin.status"))
            }
        })
        .collect()
}

pub(crate) fn check(mut document: Document<'_>, bytes: usize, replacing: bool) -> Verdict {
    if !replacing {
        for index in status_pictures(&Page { document: &document, bytes })? {
            document.tree.nodes[index].kind = NodeKind::Image as u8;
        }
    }
    let page = &Page { document: &document, bytes };
    if let Some((index, _)) = page.nodes().find(|(_, node)| INPUTS.iter().any(|&kind| Page::is(node, kind))) {
        return Err(Refusal::at(Place::Node(index), "A skin screen has no inputs"));
    }
    limits(page)?;
    Profile::Background.views(page)?;
    Profile::Background.surfaces(page)?;
    let operations = &page.document.program.operations;
    if operations.iter().any(|op| matches!(op, ActionOp::Emit(..))) {
        return refuse("A skin screen sends no events to the app");
    }
    functions(page, replacing)
}

fn limits(page: &Page) -> Verdict {
    let document = page.document;
    let too_many = [
        (document.tree.nodes.len() > 2048, "A skin screen has at most 2048 views"),
        (document.program.expressions.len() > 8192, "A skin screen has at most 8192 expressions"),
        (document.slots.len() > 128, "A skin screen has at most 128 states"),
        (document.sources.len() > 8, "A skin screen has at most 8 sources"),
        (document.program.actions.len() > 512, "A skin screen has at most 512 actions"),
        (!document.vectors().is_empty(), "A skin screen has no vector paths"),
    ];
    if let Some((_, reason)) = too_many.into_iter().find(|&(broken, _)| broken) {
        return refuse(reason);
    }
    let other_meta = document.meta.is_some_and(|meta| {
        page.record(meta).is_none_or(|fields| fields.iter().any(|(key, _)| key != "contractVersion"))
    });
    if other_meta {
        return refuse("A skin screen declares no screen settings but contractVersion");
    }
    if !page.fits_value_budget(512 * 1024) {
        return refuse("The state of a skin screen is too large");
    }
    Ok(())
}

fn functions(page: &Page, replacing: bool) -> Verdict {
    for (index, &name) in page.document.functions.iter().enumerate() {
        if replacing || !FUNCTIONS.contains(&page.string(name)) {
            let reason = format!("A skin screen can't call {}", page.string(name));
            return Err(Refusal::at(Place::Function(index), reason));
        }
    }
    Ok(())
}
