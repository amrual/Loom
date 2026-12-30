use crate::{Builtin, PropKey};

pub const VIEWS: &[&str] = &[
    "VStack",
    "HStack",
    "ZStack",
    "Text",
    "Image",
    "Spacer",
    "Divider",
    "Button",
    "Toggle",
    "TextField",
    "SearchField",
    "TokenField",
    "Slider",
    "Progress",
    "ScrollView",
    "Pager",
    "List",
    "LazyGrid",
    "Grid",
    "Rect",
    "Circle",
    "Path",
    "MetalView",
    "Group",
    "Wrap",
    "Spinner",
    "StepSlider",
    "Media",
    "Scene3D",
    "Particles",
    "Segments",
    "ViewThatFits",
    "RadialProgress",
    "InfiniteProgress",
    "VoiceBlob",
    "PieChart",
    "Chart",
    "ChartPreview",
    "ChartLegend",
    "Svg",
    "Span",
    "Physics",
    "Mesh",
    "Light",
    "Voxels",
    "Terrain",
    "Model",
    "GlyphGrass",
    "Particles3D",
    "Emitter3D",
    "Sprites3D",
    "NavGrid",
    "Panel3D",
    "FireTimer",
    "TimePicker",
    "ColorPicker",
    "CodeField",
    "KeyEntry",
    "GlassWave",
];
pub const KEYWORDS: &[&str] = &[
    "after",
    "animate",
    "async",
    "await",
    "catch",
    "component",
    "content",
    "debounce",
    "else",
    "emit",
    "enum",
    "every",
    "exclusive",
    "false",
    "for",
    "from",
    "func",
    "id",
    "if",
    "import",
    "in",
    "key",
    "let",
    "meta",
    "nil",
    "pixels",
    "requires",
    "return",
    "shader",
    "slot",
    "spritesheet",
    "state",
    "throttle",
    "tilemap",
    "title",
    "true",
    "try",
    "type",
    "var",
    "voxels",
    "withAnimation",
];

pub const DEFAULT_COLORS: &[&str] = &[
    "accent",
    "accentText",
    "background",
    "black",
    "blue",
    "card",
    "clear",
    "gray",
    "green",
    "groupedBackground",
    "indigo",
    "muted",
    "orange",
    "overlay",
    "pink",
    "purple",
    "red",
    "secondary",
    "separator",
    "surface",
    "systemBlue",
    "systemOrange",
    "systemTeal",
    "systemYellow",
    "teal",
    "text",
    "track",
    "white",
    "yellow",
];

pub const DEFAULT_FONTS: &[&str] =
    &["body", "callout", "caption", "footnote", "headline", "largeTitle", "subheadline", "title", "title2"];

pub const SYSTEM_COLORS: &[&str] = &["systemBlue", "systemOrange", "systemTeal", "systemYellow"];

const UNLISTED: &[&str] = &[
    "storyRing",
    "pressBorder",
    "bars",
    "hoverPoint",
    "changeOf",
    "borderBackground",
    "revealsSpoilers",
    "onChangeOf",
    "ticks",
    "hoverBorder",
    "peaks",
    "italic",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostVocabulary {
    pub colors: Vec<String>,
    pub fonts: Vec<String>,
    pub images: Vec<String>,
    pub capabilities: Vec<String>,
}

impl HostVocabulary {
    pub const EMPTY: Self =
        Self { colors: Vec::new(), fonts: Vec::new(), images: Vec::new(), capabilities: Vec::new() };
}

impl Default for HostVocabulary {
    fn default() -> Self {
        let owned = |names: &[&str]| names.iter().map(|&name| name.to_owned()).collect();
        Self { colors: owned(DEFAULT_COLORS), fonts: owned(DEFAULT_FONTS), ..Self::EMPTY }
    }
}

fn component_section(out: &mut String, title: &str, source: &str, word: fn(char) -> bool) {
    if source.is_empty() {
        return;
    }
    out.push_str(&format!("## {title} components\n\n"));
    let mut signature = |name: &str, parameters: Vec<&str>| {
        out.push_str(&format!("- `{name}({})`\n", parameters.join(", ")));
    };
    if let Ok(file) = crate::parse(source) {
        let mut components: Vec<_> = file.components.values().collect();
        components.sort_by_key(|c| c.loc.offset);
        for component in components {
            signature(&component.name, component.params.iter().map(|(name, _)| name.as_str()).collect());
        }
    } else {
        for (name, parameters) in crate::language::component_headers(source, word) {
            signature(name, parameters);
        }
    }
    out.push_str("\n```\n");
    out.push_str(source.trim());
    out.push_str("\n```\n\n");
}

pub fn reference(prelude: &str, components: &str, host: &HostVocabulary, word: fn(char) -> bool) -> String {
    let mut out =
        format!("# Loom reference (generated from the running engine)\n\n## Views\n\n{}\n\n", VIEWS.join(", "));
    let mut properties: Vec<_> = PropKey::ALL.iter().filter(|key| !key.is_internal()).map(|key| key.name()).collect();
    properties.retain(|name| !UNLISTED.contains(name));
    properties.sort_unstable();
    out.push_str(&format!("## Properties (use as `.name(value)` or `name:`)\n\n{}\n\n", properties.join(", ")));
    let mut aliases: Vec<_> = PropKey::aliases().iter().map(|(name, key)| format!("{name} → {}", key.name())).collect();
    aliases.extend(["direction → layoutDirection".into(), "features → fontFeatures".into()]);
    aliases.sort();
    aliases.dedup();
    out.push_str(&format!("Aliases: {}\n\n", aliases.join(", ")));
    out.push_str("Shorthand modifiers: bold(), fillWidth(), fillHeight(), grow(), border(), shadow(), animation(), padding(h:v:top:bottom:leading:trailing:), margin(h:v:top:bottom:leading:trailing:), lineHeight(n)/lineHeight(points:), cornerRadius(topLeading:topTrailing:bottomLeading:bottomTrailing:), border(color, top:bottom:leading:trailing:), border(color, width, dash:), frame(width:height:min…:max…:), offset(x:y:), font(size:weight:)\n\n");
    let functions = Builtin::ALL.iter().map(|function| function.name());
    let functions: Vec<_> = functions.filter(|name| *name != "entries" && !name.starts_with('#')).collect();
    out.push_str(&format!("## Functions\n\n{} (aliases: len, string, tr, sorted, reversed, where)\n\nWith a lambda (`x => e`, `(x, i) => e`): map, filter, sum, sortBy, any, all, count, first, findIndex, minBy, maxBy, reduce, groupBy, find\n\n", functions.join(", ")));
    out.push_str(&format!("## Keywords\n\n{}\n\n", KEYWORDS.join(", ")));
    for (title, source) in [("Prelude", prelude), ("User", components)] {
        component_section(&mut out, title, source.strip_prefix('\u{feff}').unwrap_or(source), word);
    }
    for (title, items) in [
        ("Theme colour tokens", &host.colors),
        ("Font styles", &host.fonts),
        ("Images", &host.images),
        ("Host capabilities", &host.capabilities),
    ] {
        if items.is_empty() {
            continue;
        }
        let mut items: Vec<_> = items.iter().map(String::as_str).collect();
        items.sort_by(|a, b| loom_strings::canonical(a).cmp(&loom_strings::canonical(b)));
        out.push_str(&format!("## {title}\n\n{}\n\n", items.join(", ")));
        if title == "Images" {
            out.push_str("Any other name is drawn as an SF Symbol.\n\n");
        }
    }
    out
}
