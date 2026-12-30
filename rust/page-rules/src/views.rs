use loom_compiler::{NodeKind, PropKey};
use loom_runtime::model::PropertyValue;

use crate::page::{Page, Place, Refusal, Verdict};

#[derive(Clone, Copy)]
pub(crate) enum Profile {
    Plugin,
    Background,
    Widget,
    Overlay,
}

struct Blocked {
    name: &'static str,
    kinds: &'static [NodeKind],
    props: &'static [PropKey],
    profiles: &'static [Profile],
    reason: &'static str,
}

impl Blocked {
    const fn new(
        name: &'static str,
        kinds: &'static [NodeKind],
        props: &'static [PropKey],
        profiles: &'static [Profile],
        reason: &'static str,
    ) -> Self {
        Self { name, kinds, props, profiles, reason }
    }
}

const ALL: &[Profile] = &[Profile::Plugin, Profile::Background, Profile::Widget, Profile::Overlay];
const BACKGROUND: &[Profile] = &[Profile::Background];
const NO_GAME_ART: &[Profile] = &[Profile::Background, Profile::Overlay];

const BLOCKED: &[Blocked] = &[
    Blocked::new(
        "Media",
        &[NodeKind::Media],
        &[],
        ALL,
        "it plays account photos and videos through the app's media players, which reaches host data",
    ),
    Blocked::new(
        "CodeField",
        &[NodeKind::CodeField],
        &[],
        ALL,
        "it imitates Telegram's sign-in code entry, a phishing risk; use TextField",
    ),
    Blocked::new(
        "Svg",
        &[NodeKind::Svg],
        &[PropKey::Svg],
        ALL,
        "compiled vector paths are not bounded by the add-on budget; use SF Symbols or package images",
    ),
    Blocked::new("Scene3D", &[NodeKind::Scene3D], &[], BACKGROUND, "background entries have no visible view"),
    Blocked::new(
        "Particles",
        &[NodeKind::Particles],
        &[PropKey::Particles],
        BACKGROUND,
        "background entries have no visible view",
    ),
    Blocked::new(
        ".shader",
        &[],
        &[PropKey::Shader],
        &[Profile::Plugin, Profile::Background, Profile::Widget],
        "shaders are only available in screen overlays, which use the built-in shaders under a GPU time budget",
    ),
    Blocked::new("Physics", &[], &[PropKey::Physics], BACKGROUND, "background entries have no visible view"),
    Blocked::new(
        "Physics",
        &[],
        &[PropKey::Physics],
        &[Profile::Overlay],
        "screen overlays stay on screen for long; physics runs as one-shot effects in add-on pages, panels and tabs, and continuously only in message widgets, which pause off screen",
    ),
    Blocked::new(
        "Sprite and Tilemap",
        &[],
        &[PropKey::Game],
        NO_GAME_ART,
        "game art runs a continuous game clock; it is only available in message widgets and in continuous Physics in add-on pages",
    ),
    Blocked::new(".rasterize", &[], &[PropKey::Rasterize], ALL, "bitmaps of any size can exhaust memory"),
    Blocked::new(".replicate", &[], &[PropKey::Replicate], ALL, "replicated layers multiply past the view budget"),
    Blocked::new(
        ".onDrop",
        &[],
        &[PropKey::OnDrop, PropKey::OnDropHover],
        ALL,
        "it would receive files and text dragged from Telegram and other apps",
    ),
    Blocked::new(
        "markdown and rich text",
        &[],
        &[PropKey::Markdown, PropKey::Rich],
        ALL,
        "links and mentions in rich text open app destinations without the link allowlist",
    ),
    Blocked::new(".mask(content)", &[], &[PropKey::MaskContent], ALL, "view masks are not reviewed for add-ons yet"),
    Blocked::new(
        "sound",
        &[],
        &[PropKey::Sound, PropKey::Audio],
        &[Profile::Widget, Profile::Overlay],
        "message widgets and screen overlays play no sound",
    ),
];

const VIEWS: &[&str] = &[
    "VStack",
    "HStack",
    "ZStack",
    "Group",
    "Spacer",
    "Divider",
    "Text",
    "Image",
    "Rectangle",
    "Circle",
    "Button",
    "Toggle",
    "TextField",
    "SearchField",
    "TokenField",
    "TimePicker",
    "ColorPicker",
    "Slider",
    "StepSlider",
    "Segments",
    "Progress",
    "RadialProgress",
    "InfiniteProgress",
    "Spinner",
    "ScrollView",
    "Pager",
    "List",
    "LazyGrid",
    "HList",
    "Grid",
    "Wrap",
    "ViewThatFits",
    "PieChart",
    "Chart",
    "ChartPreview",
    "ChartLegend",
    "VoiceBlob",
    "FireTimer",
];
const DRAWN: &[&str] = &["Scene3D", "Particles"];
const OVERLAY_VIEWS: &[&str] = &[
    "VStack",
    "HStack",
    "ZStack",
    "Group",
    "Spacer",
    "Text",
    "Image",
    "Rectangle",
    "Circle",
    "Button",
    "Grid",
    "Wrap",
    "VoiceBlob",
    "Scene3D",
    "Particles",
];

const MATERIALS: &str = "window, light, dark, ultraDark, hudWindow, titlebar, menu";
const SURFACES: usize = 16;

impl Profile {
    fn audience(self) -> &'static str {
        match self {
            Profile::Plugin => "add-ons",
            Profile::Background => "background add-on entries",
            Profile::Widget => "message widgets",
            Profile::Overlay => "screen overlays",
        }
    }

    fn allowed(self) -> Vec<&'static str> {
        match self {
            Profile::Plugin | Profile::Widget => [VIEWS, DRAWN].concat(),
            Profile::Background => VIEWS.to_vec(),
            Profile::Overlay => OVERLAY_VIEWS.to_vec(),
        }
    }

    fn blocked(self) -> impl Iterator<Item = &'static Blocked> {
        BLOCKED.iter().filter(move |entry| entry.profiles.iter().any(|&profile| profile as u8 == self as u8))
    }

    pub(crate) fn views(self, page: &Page) -> Verdict {
        let always = [NodeKind::Conditional, NodeKind::ForEach, NodeKind::Bind];
        let allowed: Vec<_> = self.allowed().into_iter().filter_map(NodeKind::named).chain(always).collect();
        for (index, node) in page.nodes() {
            if !allowed.iter().any(|&kind| Page::is(node, kind)) {
                return Err(Refusal::at(Place::Node(index), self.kind_message(node.kind)));
            }
            for (key, _) in page.props(node) {
                if let Some(entry) = self.blocked().find(|entry| entry.props.iter().any(|&prop| prop as u16 == key)) {
                    return Err(Refusal::at(Place::Node(index), self.blocked_message(entry)));
                }
            }
        }
        Ok(())
    }

    fn blocked_message(self, entry: &Blocked) -> String {
        format!("{} is one of the unsupported views in {}: {}", entry.name, self.audience(), entry.reason)
    }

    fn kind_message(self, code: u8) -> String {
        let same = |kind: NodeKind| kind as u16 == u16::from(code);
        if let Some(entry) = self.blocked().find(|entry| entry.kinds.iter().any(|&kind| same(kind))) {
            return self.blocked_message(entry);
        }
        let kind = NodeKind::ALL.iter().copied().find(|&kind| same(kind));
        let name = VIEWS
            .iter()
            .chain(DRAWN)
            .copied()
            .chain(BLOCKED.iter().map(|entry| entry.name))
            .find(|name| kind.is_some() && NodeKind::named(name) == kind)
            .or(kind.map(NodeKind::name))
            .unwrap_or("unknown");
        format!("{name} is one of the unsupported views in {}; use {}", self.audience(), self.allowed().join(", "))
    }

    pub(crate) fn surfaces(self, page: &Page) -> Verdict {
        let carries = |node| page.prop(node, PropKey::Backdrop).is_some();
        let mut count = 0;
        for (index, node) in page.nodes() {
            if !carries(node) {
                continue;
            }
            for (key, value) in page.props(node) {
                if key != PropKey::Backdrop as u16 {
                    continue;
                }
                let names_material = match value {
                    PropertyValue::Constant(value) => page.record(value).is_some_and(|fields| fields.has("material")),
                    PropertyValue::Expression(expr) => page.builds(expr, "material"),
                    _ => false,
                };
                if !names_material {
                    let reason = format!(
                        "Raw backdrop filters are one of the unsupported views in {}; use .glass(…) or .backdrop(material:) with {MATERIALS}",
                        self.audience()
                    );
                    return Err(Refusal::at(Place::Node(index), reason));
                }
            }
            count += 1;
        }
        if count == 0 {
            return Ok(());
        }
        if count > SURFACES {
            return Err(Refusal::page(format!(
                "Glass and material backgrounds are limited to {SURFACES} views per document"
            )));
        }
        let repeated = page.repeated();
        match page.nodes().find(|&(index, node)| repeated[index] && carries(node)) {
            Some((index, _)) => Err(Refusal::at(
                Place::Node(index),
                "Glass and material backgrounds can't repeat inside for loops or lists; put one behind the whole list",
            )),
            None => Ok(()),
        }
    }
}
