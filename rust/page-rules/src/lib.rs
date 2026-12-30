#![forbid(unsafe_code)]

mod effects;
mod libraries;
mod page;
mod particles;
mod views;
mod widget;

use loom_runtime::{binary::DecodeProfile, document::decode};

pub use page::{Place, Refusal};
use views::Profile;

pub fn check(set: &str, bytes: &[u8]) -> Option<Refusal> {
    let rules: fn(&page::Page) -> page::Verdict = match set {
        "widget" => widget::check,
        "plugin" => |page| {
            Profile::Plugin.views(page)?;
            effects::check(page)?;
            Profile::Plugin.surfaces(page)
        },
        "pluginBackground" => |page| {
            Profile::Background.views(page)?;
            Profile::Background.surfaces(page)
        },
        _ => return Some(Refusal::page(format!("unknown rule set {set}"))),
    };
    match decode(bytes, DecodeProfile::Standard) {
        Ok(document) => rules(&page::Page { document, bytes: bytes.len() }).err(),
        Err(error) => Some(Refusal::page(format!("the page cannot be read: {}", error.message))),
    }
}
