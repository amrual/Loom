//! What a page uses that older engines of add-ons don't have, as `LoomPluginEngine` of the app finds it.

use loom_compiler::{NodeKind, PropKey};
use loom_runtime::{
    document::{Document, Instruction},
    model::{Node, PropertyValue, Value},
};

use crate::page::{Fields, Page};

#[derive(Debug, PartialEq, Eq)]
pub struct Feature {
    /// The first engine version that has it.
    pub version: &'static str,
    pub name: String,
}

/// The app counts this one only for a page that is shown in the foreground.
pub const PARTICLES: &str = "Particles";

const EFFECTS: &str = "1.2.0";
const COMPOSER_LINE: &str = "1.3.0";
const BOT: &str = "1.4.0";
const GAMES: &str = "1.5.0";
const HAPTICS: &str = "1.6.0";
const ASCII_SCENES: &str = "1.7.0";
const CHARACTERS: &str = "1.8.0";
const PAYMENTS: &str = "1.9.0";

/// In the order in which the app lists them.
pub fn engine_features(document: &Document<'_>) -> Vec<Feature> {
    let page = Page { document, bytes: 0 };
    // Most pages set none of these, and every page is asked when it is read: look at the nodes only then.
    let [mut physics, mut particles, mut game, mut three] = [false; 4];
    for property in &document.tree.properties {
        physics |= property.key == PropKey::Physics as u16;
        particles |= property.key == PropKey::Particles as u16;
        game |= property.key == PropKey::Game as u16;
        three |= property.key == PropKey::Scene3d as u16 || property.key == PropKey::Node3d as u16;
    }
    let functions: Vec<&str> =
        page.document.functions.iter().map(|&id| page.string(id)).collect();
    let handlers: Vec<&str> = page.handlers().collect();
    let calls = |name: &str| functions.iter().any(|known| loom_strings::equal(known, name));
    let calls_of = |prefix: &str| functions.iter().any(|name| name.starts_with(prefix));
    let handles = |name: &str| handlers.iter().any(|known| loom_strings::equal(known, name));
    let mut found = Vec::new();
    let mut add = |version, name: &str| found.push(Feature { version, name: name.to_owned() });

    if physics || calls_of("p2d.") {
        add(EFFECTS, "Physics or p2d");
    }
    if particles || page.nodes().any(|(_, node)| Page::is(node, NodeKind::Particles)) {
        add(EFFECTS, PARTICLES);
    }
    if handles("composerInput") || handles("composerCommand") {
        add(COMPOSER_LINE, "on composerInput or on composerCommand");
    }
    if calls_of("bot.") {
        add(BOT, "bot.call");
    }
    let (mut container_count, mut continuous) = (0, false);
    if physics {
        for (_, node) in page.nodes() {
            let mut has_physics = false;
            for (key, value) in page.props(node) {
                if key == PropKey::Physics as u16 {
                    has_physics = true;
                    continuous |= is_continuous(&page, value);
                }
            }
            container_count += usize::from(has_physics);
        }
    }
    if continuous {
        add(GAMES, "Physics(continuous: true)");
    }
    if container_count > 1 {
        add(GAMES, "several Physics containers");
    }
    if calls("p2d.steer") {
        add(GAMES, "p2d.steer");
    }
    if game {
        add(GAMES, "Sprite");
    }
    if container_count > 0 && (handles("tick") || handles("fixedTick")) {
        add(GAMES, "on tick next to Physics");
    }
    if calls_of("haptic.") {
        add(HAPTICS, "haptic");
    }
    if three && ascii_scene(&page) {
        add(ASCII_SCENES, "Scene3D .ascii");
    }
    if let Some(name) = ["plugin.snapshot", "plugin.share"].into_iter().find(|name| calls(name)) {
        add(CHARACTERS, name);
    }
    if three && several_scenes(&page) {
        add(CHARACTERS, "several Scene3D views");
    } else if let Some(name) =
        ["g3d.time", "g3d.path", "g3d.reachable", "g3d.nearestFree"].into_iter().find(|name| calls(name))
    {
        add(CHARACTERS, name);
    } else if handles("hover3d") {
        add(CHARACTERS, "on hover3d");
    } else if let Some(name) = three.then(|| character(&page)).flatten() {
        add(CHARACTERS, &name);
    }
    if calls("plugin.pay") {
        add(PAYMENTS, "plugin.pay");
    }
    if calls_of("socket.") {
        add(PAYMENTS, "socket");
    }
    if let Some(name) = three.then(|| glyphs_or_materials(&page)).flatten() {
        add(PAYMENTS, name);
    }
    found
}

fn is_continuous<'a>(page: &'a Page<'a>, value: PropertyValue) -> bool {
    match value {
        PropertyValue::Constant(value) => page
            .record(value)
            .and_then(|fields| fields.get("continuous"))
            .is_some_and(|value| page.truthy(value)),
        PropertyValue::Expression(expr) => page.builds(expr, "continuous"),
        _ => false,
    }
}

/// What an expression does, one step at a time: the keys of a record it builds, or a value it pushes.
enum Step<'p> {
    Record(Vec<&'p str>),
    Push(Value),
}

fn steps<'p>(page: &'p Page<'p>, value: PropertyValue) -> impl Iterator<Item = Step<'p>> {
    let code = match value {
        PropertyValue::Expression(expr) => page.code(expr).unwrap_or_default(),
        _ => &[],
    };
    code.iter().filter_map(|instruction| match instruction {
        Instruction::Record(keys) => {
            let keys = keys.slice(&page.document.program.literal_keys).unwrap_or_default();
            Some(Step::Record(keys.iter().map(|&key| page.string(key)).collect()))
        }
        Instruction::Push(value) => Some(Step::Push(*value)),
        _ => None,
    })
}

fn has(keys: &[&str], name: &str) -> bool {
    keys.iter().any(|key| loom_strings::equal(key, name))
}

/// The values of `scene3d` and `node3d`, with whether it is the scene's.
fn scene_values<'p>(page: &'p Page<'p>) -> impl Iterator<Item = (bool, PropertyValue)> + 'p {
    page.nodes().flat_map(move |(_, node)| {
        page.props(node).filter_map(|(key, value)| {
            let scene = key == PropKey::Scene3d as u16;
            (scene || key == PropKey::Node3d as u16).then_some((scene, value))
        })
    })
}

fn ascii_scene<'p>(page: &'p Page<'p>) -> bool {
    scene_values(page).any(|(_, value)| match value {
        PropertyValue::Constant(value) => page.record(value).is_some_and(|fields| fields.has("ascii")),
        _ => steps(page, value).any(|step| matches!(step, Step::Record(keys) if has(&keys, "ascii"))),
    })
}

fn several_scenes(page: &Page) -> bool {
    let shows = |node: &Node| Page::is(node, NodeKind::Scene3D) && page.prop(node, PropKey::Scene3d).is_some();
    let scenes: Vec<usize> = page.nodes().filter(|(_, node)| shows(node)).map(|(index, _)| index).collect();
    let &[scene] = scenes.as_slice() else { return scenes.len() > 1 };
    let mut parents = vec![None; page.document.tree.nodes.len()];
    for (index, node) in page.nodes() {
        for child in node.children.slice(&page.document.tree.children).unwrap_or_default() {
            if let Some(parent) = parents.get_mut(child.0 as usize) {
                *parent = Some(index);
            }
        }
    }
    let repeats = |node: &Node| {
        [NodeKind::ForEach, NodeKind::List, NodeKind::Hlist].into_iter().any(|kind| Page::is(node, kind))
    };
    std::iter::successors(parents[scene], |&at| parents[at])
        .take(parents.len())
        .any(|at| repeats(&page.document.tree.nodes[at]))
}

const NODE_KEYS: [(&str, &str); 16] = [
    ("footIK", ".footIK"),
    ("lookAt", ".lookAt"),
    ("springs", ".springBones"),
    ("locomotion", ".locomotion"),
    ("asciiExposure", ".ascii(exposure:) on a 3D node"),
    ("asciiFill", ".ascii(fill:) on a 3D node"),
    ("asciiEdges", ".ascii(edges:) on a 3D node"),
    ("asciiDetail", ".ascii(detail:) on a 3D node"),
    ("asciiTint", ".ascii(tint:) on a 3D node"),
    ("hoverable", ".hoverable"),
    ("part", "Model .part"),
    ("grass", "GlyphGrass"),
    ("navgrid", "NavGrid"),
    ("sway", ".sway"),
    ("particles", "Particles3D"),
    ("meshes", "Model .meshes"),
];
const SCENE_ONLY_KEYS: [&str; 11] =
    ["camera", "shadows", "paused", "gravity", "seed", "fields", "timeScale", "tickHz", "layers", "tickBudget", "ascii"];
const SCENE_SHADOW_KEYS: [&str; 9] = [
    "shadowStrength",
    "shadowAmbient",
    "contactShadows",
    "hoverPaused",
    "frost",
    "gust",
    "wetness",
    "mist",
    "cloudShadows",
];
const READABLE_ASCII_KEYS: [&str; 8] =
    ["quiet", "outline", "focus", "groundDim", "aerial", "aerialRange", "crisp", "levels"];
const GLYPH_MATERIALS: [&str; 2] = ["glyphs", "water"];

fn glyph_material<'a>(page: &'a Page<'a>, value: Value) -> Option<&'a str> {
    let name = page.text(value)?;
    GLYPH_MATERIALS.into_iter().find(|kind| loom_strings::equal(name, kind))
}

fn is_text(page: &Page, value: Value, text: &str) -> bool {
    page.text(value).is_some_and(|known| loom_strings::equal(known, text))
}

fn scene_feature(has: impl Fn(&str) -> bool, vignette: bool, readable_ascii: bool) -> Option<&'static str> {
    if vignette {
        Some("Scene3D(vignette:)")
    } else if has("tiltShift") {
        Some("Scene3D(tiltShift:)")
    } else if SCENE_SHADOW_KEYS.into_iter().any(has) {
        Some("Scene3D(shadowStrength:, shadowAmbient:, contactShadows:)")
    } else {
        readable_ascii.then_some("Scene3D .ascii(quiet:, outline:, focus:, groundDim:, aerial:)")
    }
}

fn character_of_record<'a>(page: &'a Page<'a>, fields: Fields<'a>, scene: bool) -> Option<String> {
    if scene {
        let readable = fields
            .get("ascii")
            .and_then(|ascii| page.record(ascii))
            .is_some_and(|ascii| READABLE_ASCII_KEYS.into_iter().any(|key| ascii.has(key)));
        return scene_feature(|key| fields.has(key), fields.has("vignette"), readable).map(str::to_owned);
    }
    if let Some((_, name)) = NODE_KEYS.into_iter().find(|(key, _)| fields.has(key)) {
        return Some(name.to_owned());
    }
    if let Some(material) = fields.get("material") {
        let case = page.record(material).and_then(|material| material.get("case"));
        if let Some(kind) = case.and_then(|case| glyph_material(page, case)) {
            return Some(format!(".material(.{kind})"));
        }
        if let Some(kind) = glyph_material(page, material) {
            return Some(format!(".material(.{kind})"));
        }
    }
    if fields.get("ascii").is_some_and(|ascii| is_text(page, ascii, "hero")) {
        return Some(".ascii(.hero)".to_owned());
    }
    let mixes = fields.get("mix").and_then(|mix| page.list(mix))?;
    mixes
        .iter()
        .any(|&mix| page.record(mix).is_some_and(|mix| mix.has("additive")))
        .then(|| "additive .mix".to_owned())
}

fn character<'p>(page: &'p Page<'p>) -> Option<String> {
    for (scene, value) in scene_values(page) {
        if let PropertyValue::Constant(value) = value {
            if let Some(name) = page.record(value).and_then(|fields| character_of_record(page, fields, scene)) {
                return Some(name);
            }
            continue;
        }
        let (mut hero, mut ascii, mut glyphs) = (false, false, None);
        for step in steps(page, value) {
            match step {
                Step::Record(keys) if !scene => {
                    if let Some((_, name)) = NODE_KEYS.into_iter().find(|(key, _)| has(&keys, key)) {
                        return Some(name.to_owned());
                    }
                    if has(&keys, "additive") {
                        return Some("additive .mix".to_owned());
                    }
                    ascii |= has(&keys, "ascii");
                }
                Step::Record(keys) => {
                    let any = |names: &[&str]| names.iter().any(|name| has(&keys, name));
                    let vignette = has(&keys, "vignette") && any(&SCENE_ONLY_KEYS);
                    if let Some(name) = scene_feature(|key| has(&keys, key), vignette, any(&READABLE_ASCII_KEYS)) {
                        return Some(name.to_owned());
                    }
                }
                Step::Push(value) => {
                    hero |= is_text(page, value, "hero");
                    glyphs = glyph_material(page, value).or(glyphs);
                }
            }
        }
        if !scene && hero && ascii {
            return Some(".ascii(.hero)".to_owned());
        }
        if let Some(kind) = glyphs.filter(|_| !scene) {
            return Some(format!(".material(.{kind})"));
        }
    }
    None
}

/// `LoomGlyphScalars.extended`: a symbol beyond ASCII among the first 256 characters.
fn extended(text: &str) -> bool {
    text.chars().take(256).any(|c| {
        matches!(u32::from(c),
            0xA1..=0xAC | 0xAE..=0xFF | 0x2010..=0x2027 | 0x2030..=0x205E | 0x20A0..=0x20C0
            | 0x2100..=0x214F | 0x2190..=0x22FF | 0x2500..=0x27BF | 0x2800..=0x28FF)
    })
}

fn unicode(page: &Page, value: Option<Value>) -> bool {
    value.and_then(|value| page.text(value)).is_some_and(extended)
}

fn glyph_record<'a>(page: &'a Page<'a>, fields: Fields<'a>) -> Option<&'static str> {
    const PARTICLES_3D: &str = "Unicode glyphs in Particles3D";
    const ALPHABETS: &str = "Unicode glyphs in .glyphs(alphabets:)";
    let record = |fields: Fields<'a>, key| fields.get(key).and_then(|value| page.record(value));
    if fields.has("materialColors") {
        return Some("Model .materialColors");
    }
    if let Some(particles) = record(fields, "particles") {
        if unicode(page, particles.get("glyphs")) || unicode(page, particles.get("splash")) {
            return Some(PARTICLES_3D);
        }
        if record(particles, "splash").is_some_and(|splash| unicode(page, splash.get("glyphs"))) {
            return Some(PARTICLES_3D);
        }
    }
    if record(fields, "grass").is_some_and(|grass| unicode(page, grass.get("glyphs"))) {
        return Some("Unicode glyphs in GlyphGrass");
    }
    let material = record(fields, "material")?;
    if unicode(page, material.get("alphabet")) {
        return Some("Unicode glyphs in .material(.glyphs) or .material(.water)");
    }
    for (_, value) in record(material, "alphabets")?.iter() {
        if unicode(page, Some(value)) {
            return Some(ALPHABETS);
        }
        if page.record(value).is_some_and(|variant| unicode(page, variant.get("alphabet"))) {
            return Some(ALPHABETS);
        }
    }
    None
}

/// `LoomSceneDocument.pluginEngine190Feature` without the count of particle systems, which the app leaves out.
fn glyphs_or_materials<'p>(page: &'p Page<'p>) -> Option<&'static str> {
    for (_, value) in scene_values(page).filter(|&(scene, _)| !scene) {
        if let PropertyValue::Constant(value) = value {
            if let Some(name) = page.record(value).and_then(|fields| glyph_record(page, fields)) {
                return Some(name);
            }
            continue;
        }
        for step in steps(page, value) {
            match step {
                Step::Record(keys) if has(&keys, "materialColors") => return Some("Model .materialColors"),
                Step::Record(_) => {}
                Step::Push(value) => {
                    if unicode(page, Some(value)) {
                        return Some("Unicode glyphs in a 3D node");
                    }
                    if let Some(name) = page.record(value).and_then(|fields| glyph_record(page, fields)) {
                        return Some(name);
                    }
                }
            }
        }
    }
    None
}
