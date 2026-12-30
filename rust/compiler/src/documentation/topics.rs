const ORDER: &[&str] = &[
    "start",
    "state",
    "language",
    "layout",
    "lists",
    "overlays",
    "input",
    "accessibility",
    "controls",
    "views",
    "text",
    "theme",
    "skins",
    "surface",
    "animation",
    "testing",
    "troubleshooting",
    "stdlib",
    "recipes",
    "screens",
    "agents",
    "metrics",
    "effect-metrics",
    "cost-metrics",
    "hosting",
    "hosting-surfaces",
    "hosting-editor",
    "hosting-windows",
    "specialised",
    "shaders",
    "physics",
    "scene3d",
    "glyphs3d",
    "emitters3d",
    "game",
    "audio",
];
pub const SYMBOL_PAGES: &[&str] = &[
    "state",
    "language",
    "layout",
    "lists",
    "overlays",
    "input",
    "accessibility",
    "controls",
    "views",
    "text",
    "theme",
    "surface",
    "animation",
    "stdlib",
    "specialised",
    "screens",
    "physics",
    "scene3d",
    "glyphs3d",
    "emitters3d",
    "game",
    "audio",
    "shaders",
    "metrics",
    "effect-metrics",
    "hosting",
    "hosting-surfaces",
    "hosting-editor",
    "hosting-windows",
];
const PAGES: &[(&str, &str)] = include!(concat!(env!("OUT_DIR"), "/pages.rs"));

pub fn page(topic: &str) -> Option<&'static str> {
    let at = PAGES.binary_search_by_key(&topic, |(name, _)| *name).ok()?;
    Some(PAGES[at].1)
}

pub fn written() -> impl Iterator<Item = (&'static str, &'static str)> {
    let listed = ORDER.iter().filter_map(|&topic| page(topic).map(|text| (topic, text)));
    listed.chain(PAGES.iter().copied().filter(|(topic, _)| !ORDER.contains(topic)))
}

pub fn topics() -> Vec<&'static str> {
    written().map(|(topic, _)| topic).chain(["prelude", "reference", "libraries"]).collect()
}
