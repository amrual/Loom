#![forbid(unsafe_code)]

use loom_compiler::{Options, PropKey, Trust, compile, libraries::Libraries};
use loom_motion::{
    Rect,
    element_transition::{Context, Moving, Side},
};
use loom_render::{Frame, list::Layer, page_font::PageFont};
use loom_runtime::{
    access::Role,
    binary::DecodeProfile,
    controls::{batch::TextContentType, hover::CursorName, page::elastic_edges},
    display::{MaskKind, MaskOperand, named_curve, named_timing},
    model::Value as Shown,
    session::{EvaluatedProperty, Session},
    values::Values,
};
use loom_tools::{
    Value,
    check::Environment,
    docs::quote,
    json,
    lsp::server::{Hints, Host, Server},
    protocol::Fields,
};

fn ask(server: &mut Server, method: &str, params: &str, request: bool) -> Option<Value> {
    let id = if request { r#""id":1,"# } else { "" };
    let message = format!(r#"{{{id}"method":{},"params":{params}}}"#, quote(method));
    server.handle(
        Ok(json::read(message.as_bytes(), 200_000, 48, false).unwrap()),
        false,
    )
}

fn complete(marked: &str, marker: char, hints: Hints) -> (String, Value) {
    let (before, after) = marked.split_once(marker).unwrap();
    let source = format!("{before}{after}");
    let mut server = Server::new(
        Environment::default(),
        Host {
            hints,
            ..Host::default()
        },
    );
    ask(&mut server, "initialize", "{}", true).unwrap();
    let text = quote(&source);
    let document = format!(r#"{{"textDocument":{{"uri":"untitled:a","text":{text}}}}}"#);
    ask(&mut server, "textDocument/didOpen", &document, false);
    let row = before.matches('\n').count();
    let column = before.rsplit('\n').next().unwrap().encode_utf16().count();
    let params = format!(
        r#"{{"textDocument":{{"uri":"untitled:a"}},"position":{{"line":{row},"character":{column}}}}}"#
    );
    let answer = ask(&mut server, "textDocument/completion", &params, true).unwrap();
    (source, answer.field("result").field("items").clone())
}

fn theme(fonts: bool) -> Hints {
    let mut hints = Hints::default();
    hints.colors = vec!["accent".into(), "text".into()];
    if fonts {
        hints.fonts = vec!["body".into(), "title".into()];
    }
    hints
}

fn labels(marked: &str, fonts: bool) -> Vec<String> {
    let (_, items) = complete(marked, '§', theme(fonts));
    items
        .as_list()
        .unwrap()
        .iter()
        .map(|i| i.string("label").unwrap().to_owned())
        .collect()
}

#[test]
fn enum_cases_are_offered_wherever_an_enum_is_expected() {
    let declarations = concat!(
        "enum Tab { all, unread, folder(string) }\n",
        "enum Size { small, large }\n",
        "type Chat { tab: Tab, title: string }\n",
        "state tab: Tab = .all\n",
        "state title: Size = .small\n",
        "state chat: Chat = [\"tab\": .all, \"title\": \"\"]\n",
        "component Row(tab: Tab, title = \"\") { Text(title) }\n",
        "func pick(tab: Tab, fallback: Tab?) -> Tab = tab\n",
    );
    for usage in [
        r#"Button("Unread") { tab = .§ }"#,
        r#"Button("Unread") { chat.tab = .§all }"#,
        r#"Button("Unread") { tab = tab == Tab.all ? .§ }"#,
        r#"Button("Unread") { tab = tab == Tab.all ? Tab.unread : .§ }"#,
        r#"Button("Unread") { tab = tab == Tab.all ? tab == Tab.unread ? .§ }"#,
        r#"Button("Unread") { chat = ["tab": .§, "title": ""] }"#,
        "Row(tab: .§)",
        r#"Row(title: "Unread", tab: .§all)"#,
        "Text(pick(.§, nil))",
        "Text(pick(tab, .§))",
        r#"VStack { if chat.tab == .§ { Text("") } }"#,
        r#"Text("").color(chat.tab != .§all ? .accent : .text)"#,
        "VStack {\n    let size: Size = chat.tab == .§all ? .small : .large\n}",
        r#"Button("Unread") { tab = .§"#,
    ] {
        assert_eq!(
            labels(&format!("{declarations}{usage}"), false),
            ["all", "unread"],
            "{usage}"
        );
    }
    assert_eq!(
        labels(&format!("{declarations}Row(tab: .un§)"), false),
        ["unread"]
    );
    assert_eq!(
        labels(&format!(r#"{declarations}Text("").color(.§)"#), false),
        ["accent", "text"]
    );
    let actual = labels(
        &format!("{declarations}Text(chat.title == .§ ? \"\" : \"\")"),
        false,
    );
    assert_eq!(&actual[..2], ["accent", "text"]);
}

#[test]
fn modifiers_offer_their_own_values_instead_of_colours() {
    let libraries = Libraries::standard();
    for (usage, value) in [
        (r#"Text("").weight(.§)"#, "semibold"),
        (r#"Text("").fontWeight(.§)"#, "bold"),
        (r#"Image("a").symbol(size: 18, weight: .§)"#, "semibold"),
        (r#"Text("").frame(width: 20, maxWidth: .§)"#, "infinity"),
        (r#"Text("").layoutDirection(.§)"#, "leftToRight"),
        (r#"ZStack(alignment: .§) { Text("") }"#, "topLeading"),
        (r#"ScrollView(anchor: .§) { Text("") }"#, "bottom"),
    ] {
        let source = usage.replace('§', value);
        let result = compile(
            &source,
            &Options {
                trust: Trust::App,
                prelude: None,
                libraries: &libraries,
                resolver: None,
                source_id: None,
                lints: false,
                pixels: false,
            },
        );
        assert!(result.is_ok(), "{usage}");
        let actual = labels(usage, false);
        assert!(
            actual.iter().any(|label| label == value),
            "{usage}: {actual:?}"
        );
        assert!(
            !actual.iter().any(|label| label == "accent"),
            "{usage}: {actual:?}"
        );
    }
}

fn built(source: &str) -> loom_compiler::Compiled {
    let options = Options {
        trust: Trust::App,
        prelude: None,
        libraries: &Libraries::standard(),
        resolver: None,
        source_id: None,
        lints: true,
        pixels: false,
    };
    compile(source, &options).unwrap_or_else(|e| panic!("{source}: {}", e.message))
}

fn warnings(source: &str) -> Vec<String> {
    let warnings = built(source).warnings;
    warnings.iter().map(|w| w.message.clone()).collect()
}

#[test]
fn every_font_weight_is_offered_from_regular_on() {
    let weights = [
        "regular",
        "medium",
        "semibold",
        "bold",
        "heavy",
        "black",
        "ultraLight",
        "thin",
        "light",
    ];
    for usage in [
        r#"Text("a").weight(.§)"#,
        r#"Text("a").fontWeight(.§)"#,
        r#"Text("a").font(size: 14, weight: .§)"#,
        r#"Image("a").symbol(size: 18, weight: .§)"#,
    ] {
        assert_eq!(labels(usage, false), weights, "{usage}");
        for weight in weights {
            let found = warnings(&usage.replace('§', weight));
            assert!(!found.iter().any(|w| w.contains("weight")), "{found:?}");
        }
    }
    assert_eq!(labels(r#"Text("a").font(.§)"#, true), ["body", "title"]);
    assert_eq!(labels(r#"Text("a").font(size: .§)"#, true), [""; 0]);
}

const TRANSITION: Context = Context {
    frame: Rect::new(10., 10., 80., 30.),
    container_width: None,
    mirrored: false,
    own: None,
    animation: 0.,
    update_duration: 0.,
    blur_limit: 0.,
};

fn enters(name: &str) -> bool {
    let side = Side::read(name, |s| s.parse().ok());
    Moving::entering(side, TRANSITION, 0.).moves(0.)
}

fn leaves(name: &str) -> bool {
    let side = Side::read(name, |s| s.parse().ok());
    let mut moving = Moving::default();
    moving.leaving(side, TRANSITION, 0.);
    name == "fade" || moving.travels()
}

#[test]
fn a_transition_after_a_dot_offers_every_entrance_that_plays() {
    let usage = r#"Rect().transition(.§)"#;
    let names = labels(usage, false);
    for name in &names {
        assert_eq!(warnings(&usage.replace('§', name)), [""; 0], "{name}");
        assert!(enters(name), "{name}");
    }
    assert!(!enters("unknown"));
    assert_eq!(
        names,
        [
            "fade",
            "pop",
            "slide",
            "bounce",
            "slideLeading",
            "grow",
            "springGrow",
            "softGrow",
            "slideRight",
            "slideLeft",
            "slideBottom",
            "slideTop",
            "slideRightFade",
            "slideLeftFade",
            "slideBottomFade",
            "slideTopFade",
        ]
    );
}

#[test]
fn a_transition_in_quotes_offers_the_names_of_its_side() {
    let mut entrances = labels(r#"Rect().transition(.§)"#, false);
    let unfinished = r#"Rect().transition("§|shrink")"#;
    assert_eq!(labels(unfinished, false), entrances);
    entrances.extend(
        [
            "grow|shrink",
            "springGrow|springShrink",
            "softGrow|softShrink",
        ]
        .map(String::from),
    );
    let whole = labels(r#"Rect().transition("§")"#, false);
    assert_eq!(whole, entrances);
    for name in &whole {
        let (enter, exit) = name.split_once('|').unwrap_or((name, "fade"));
        assert!(enters(enter) && leaves(exit), "{name}");
    }
    let exits = labels(r#"Rect().transition("grow@0.9|§")"#, false);
    assert!(exits.iter().all(|name| leaves(name)), "{exits:?}");
    assert!(!leaves("unknown") && !leaves("pop"));
    assert_eq!(
        exits,
        [
            "fade",
            "shrink",
            "springShrink",
            "softShrink",
            "slideRight",
            "slideLeft",
            "slideBottom",
            "slideTop",
            "slideRightFade",
            "slideLeftFade",
            "slideBottomFade",
            "slideTopFade",
        ]
    );
    assert_eq!(
        labels(r#"Rect().transition(mode == "a" ? "softG§" : "")"#, false),
        ["softGrow", "softGrow|softShrink"]
    );
    for usage in [
        r#"Rect().transition(mode == "§" ? .fade : .pop)"#,
        r#"Rect().accessibilityRole(kind != "§" ? "link" : "none")"#,
    ] {
        assert_eq!(labels(usage, false), [""; 0], "{usage}");
    }
    for text in ["grow/0.2/§", "grow+§", "grow|fade+§"] {
        let usage = format!(r#"Rect().transition("{text}")"#);
        assert_eq!(labels(&usage, false), [""; 0], "{usage}");
    }
    assert_eq!(
        labels(r#"Rect().transition("softGrow|soft§")"#, false),
        ["softShrink"]
    );
}

#[test]
fn every_accessibility_role_is_offered() {
    let roles = [
        "button",
        "buttonWithChildren",
        "checkBox",
        "radioButton",
        "radioGroup",
        "switch",
        "staticText",
        "staticTextValue",
        "link",
        "image",
        "slider",
        "levelIndicator",
        "progressIndicator",
        "group",
        "groupWithChildren",
        "menu",
        "menuItem",
        "row",
        "tabGroup",
        "sensitive",
        "none",
    ];
    for usage in [
        r#"Rect().accessibilityRole("§")"#,
        r#"Rect().accessibility("a", role: "§")"#,
        r#"Rect().accessibility(role: "§")"#,
        r#"Rect().accessibility(role: kind == "" ? "§" : "button")"#,
        r#"Rect().accessibility(role: kind == "" ? "none" : "§")"#,
    ] {
        assert_eq!(labels(usage, false), roles, "{usage}");
    }
    for role in roles {
        assert!(role == "none" || Role::named(role).is_some(), "{role}");
    }
}

#[test]
fn accessibility_roles_stay_out_of_spoken_text_and_comparisons() {
    for usage in [
        r#"Rect().accessibility("§", role: "button")"#,
        r#"Rect().accessibility(label: "§")"#,
        r#"Rect().accessibility("New login", role: "groupWithChildren", value: "§")"#,
        r#"Rect().accessibility(help: "§")"#,
        r#"Rect().accessibility(role: kind == "§" ? "none" : "button")"#,
    ] {
        assert_eq!(labels(usage, false), [""; 0], "{usage}");
    }
}

#[test]
fn date_styles_are_offered_for_the_style_argument() {
    let styles = [
        "short",
        "medium",
        "long",
        "full",
        "time",
        "dateTime",
        "shortDateTime",
        "longDateTime",
        "mediumDateTime",
        "dateTimeSeconds",
        "d MMM yyyy",
        "MMMM d",
    ];
    for usage in [
        r#"Text(formatDate(0, "§", "en_US", "UTC"))"#,
        r#"Text(formatDate(0, style: "§"))"#,
        r#"Text(formatDate(0, mode == "time" ? "§" : "short"))"#,
        r#"Text(formatDate(0, mode == "time" ? "time" : "§"))"#,
        r#"Text((0).formatDate("§"))"#,
    ] {
        assert_eq!(labels(usage, false), styles, "{usage}");
    }
    assert_eq!(
        labels(r#"Text(formatDate(0, "sh§"))"#, false),
        ["short", "shortDateTime"]
    );
}

#[test]
fn date_styles_stay_out_of_other_arguments_and_comparisons() {
    for usage in [
        r#"Text(formatDate("§"))"#,
        r#"Text(formatDate(0, "medium", "§", "UTC"))"#,
        r#"Text(formatDate(0, "medium", "en_US", "§"))"#,
        r#"Text(formatDate(0, style: "short", locale: "§"))"#,
        r#"Text((0).formatDate("medium", "§"))"#,
        r#"Text(formatDate(0, mode == "§" ? "time" : "short"))"#,
    ] {
        assert_eq!(labels(usage, false), [""; 0], "{usage}");
    }
}

#[test]
fn a_span_offers_its_kerning_and_its_pill() {
    for name in ["kerning", "pill"] {
        let usage = format!(r#"Text {{ Span("a").{name}§ }}"#);
        assert_eq!(labels(&usage, false), [name], "{usage}");
    }
}

#[test]
fn every_material_of_a_3d_mesh_is_offered() {
    let names = labels("Mesh(.box).material(.§)", false);
    assert_eq!(names, ["lambert", "unlit", "pbr", "gloss", "shader", "glyphs", "water"]);
}

fn offered(quoted: &str) -> Vec<String> {
    let names = labels(quoted, false);
    let dotted = quoted.replace(r#""§""#, ".§");
    assert_eq!(labels(&dotted, false), names, "{dotted}");
    for name in &names {
        let [text, case] = [quoted, &dotted].map(|usage| {
            let page = built(&usage.replace('§', name));
            let found: Vec<_> = page.warnings.iter().map(|w| &w.message).collect();
            assert!(found.is_empty(), "{usage} {name}: {found:?}");
            loom_compiler::dump::dump(&page.document)
        });
        assert_eq!(text, case, "{quoted} {name}");
    }
    names
}

fn engine<T>(
    quoted: &str,
    name: &str,
    key: PropKey,
    read: impl Fn(EvaluatedProperty, Values<'_>) -> T,
) -> T {
    let bytes = built(&quoted.replace('§', name))
        .document
        .encoded()
        .unwrap();
    let document = loom_runtime::document::decode(&bytes, DecodeProfile::Bundled).unwrap();
    let session = Session::open(document, loom_runtime::model::Trust::App).unwrap();
    let mut properties = session.properties().iter();
    let property = properties.find(|p| p.key == key as u16).unwrap();
    read(*property, session.values())
}

#[test]
fn every_blend_mode_offered_is_drawn() {
    let usage = r#"Rect().blend("§")"#;
    let names = offered(usage);
    let draws = |name: &str| {
        engine(usage, name, PropKey::Blend, |property, values| {
            let Shown::String(id) = property.value else {
                panic!("{name}")
            };
            Layer::blend(values.string(id).unwrap(), Frame::default()).is_some()
        })
    };
    for name in &names {
        assert!(draws(name), "{name}");
    }
    for name in ["sourceAtop", "sourceIn", "sourceOver", "unknown"] {
        assert!(!draws(name) && !names.iter().any(|n| n == name), "{name}");
    }
    assert_eq!(names.len(), 23);
}

#[test]
fn every_mask_offered_is_drawn() {
    let usage = r#"Rect().mask("§")"#;
    let kind = |name: &str| {
        engine(usage, name, PropKey::Mask, |property, values| {
            let mask = MaskOperand::resolve(values, property.value).unwrap();
            mask.map(|mask| mask.kind())
        })
    };
    assert_eq!(
        offered(usage),
        ["circle", "capsule", "shimmer", "thinking", "pending"]
    );
    let labelled = r#"Rect().mask(shape: "§")"#;
    assert_eq!(offered(labelled), offered(usage));
    for name in offered(labelled) {
        let [plain, shape] = [usage, labelled].map(|usage| {
            let page = built(&usage.replace('§', &name));
            loom_compiler::dump::dump(&page.document)
        });
        assert_eq!(plain, shape, "{name}");
    }
    assert_eq!(
        ["circle", "capsule", "shimmer", "thinking", "pending", "row"].map(kind),
        [
            Some(MaskKind::Circle),
            Some(MaskKind::Capsule),
            Some(MaskKind::Shimmer),
            Some(MaskKind::Sweep),
            Some(MaskKind::Sweep),
            None,
        ]
    );
}

#[test]
fn a_shape_and_a_rendering_mode_offer_what_the_compiler_takes() {
    for (usage, names) in [
        (r#"Rect().hitShape("§")"#, ["circle", "rect"]),
        (r#"Image("a").renderingMode("§")"#, ["original", "template"]),
    ] {
        assert_eq!(offered(usage), names);
        let options = Options {
            trust: Trust::App,
            prelude: None,
            libraries: &Libraries::standard(),
            resolver: None,
            source_id: None,
            lints: false,
            pixels: false,
        };
        assert!(compile(&usage.replace('§', "unknown"), &options).is_err());
    }
}

#[test]
fn elastic_edges_content_types_and_cursors_are_known_to_the_engine() {
    let edges = offered(r#"ScrollView { Text("a") }.elastic("§")"#);
    let known: Vec<_> = edges
        .iter()
        .map(|n| (n.as_str(), elastic_edges(n)))
        .collect();
    assert_eq!(
        known,
        [
            ("both", (true, true)),
            ("top", (true, false)),
            ("bottom", (false, true)),
            ("leading", (true, false)),
            ("trailing", (false, true)),
            ("none", (false, false)),
        ]
    );
    let field = "state name = \"\"\nTextField(\"\", text: $name)";
    let types = offered(&format!(r#"{field}.contentType("§")"#));
    assert_eq!(types, ["username", "password", "oneTimeCode"]);
    for name in &types {
        assert!(TextContentType::parse(name).is_some(), "{name}");
    }
    let cursors = offered(r#"Rect().cursor("§")"#);
    assert_eq!(cursors, CursorName::COMPLETION_NAMES);
    for name in &cursors {
        assert!(CursorName::parse(name).is_some(), "{name}");
    }
}

#[test]
fn curves_are_offered_where_they_play() {
    for usage in [
        r#"Rect().animation("§")"#,
        r#"Rect().animation(value: "§")"#,
        r#"Rect().colorAnimation(value: "§", delay: 0.1)"#,
        r#"Rect().animation(duration: 0.3, curve: "§")"#,
        r#"Rect().colorAnimation(duration: 0.3, curve: "§")"#,
    ] {
        let names = offered(usage);
        assert_eq!(names.len(), 9, "{usage}");
        for name in &names {
            assert!(named_curve(name).1.is_some(), "{name}");
        }
    }
    let names = offered(r#"Rect().keyframes(opacity: [0, 1], duration: 1, curve: "§")"#);
    assert_eq!(names, ["easeIn", "easeOut", "easeInOut", "linear"]);
    for name in &names {
        assert!(named_timing(name).is_some(), "{name}");
    }
    assert!(named_timing("spring").is_none());
    assert_eq!(labels(r#"Rect().animation(duration: .§)"#, false), [""; 0]);
}

#[test]
fn a_font_offers_its_designs_and_weights_in_both_forms() {
    let weights = offered(r#"Text("a").font(size: 14, weight: "§")"#);
    assert_eq!(weights.len(), 9);
    for usage in [r#"Text("a").weight("§")"#, r#"Text("a").fontWeight("§")"#] {
        assert_eq!(offered(usage), weights, "{usage}");
    }
    for usage in [
        r#"Text("a").fontDesign("§")"#,
        r#"Text("a").font(size: 14, design: "§")"#,
    ] {
        let names = offered(usage);
        assert_eq!(names, ["default", "rounded", "serif", "monospaced", "app"]);
        for name in &names {
            engine(usage, name, PropKey::FontDesign, |property, values| {
                let font = PageFont::local(&[property], values).unwrap();
                assert_eq!(font.design, Some(name.as_str()));
            });
        }
    }
}

#[test]
fn markdown_offers_modes_that_read_different_marks() {
    let usage = r#"Text("a").markdown("§")"#;
    let source = "**bold** ||hidden|| [link](https://a.b)";
    let shown = |name: &str| {
        engine(usage, name, PropKey::Markdown, |property, values| {
            values
                .with_markdown_runs(property.value, source.into(), Shown::Null, |text, _, _| {
                    text
                })
                .unwrap()
        })
    };
    assert_eq!(offered(usage), ["rich", "links", "medium"]);
    assert_eq!(
        ["rich", "links", "medium"].map(shown),
        [
            "bold hidden link",
            "**bold** ||hidden|| link",
            "bold ||hidden|| link",
        ]
    );
}

#[test]
fn text_values_are_offered_in_quotes() {
    for usage in [
        r#"Text("a").lineBreak("§")"#,
        r#"Text("a").truncation("§")"#,
    ] {
        assert_eq!(
            offered(usage),
            ["tail", "middle", "head", "balance", "clip"],
            "{usage}"
        );
    }
    let usage = r#"Text("a").textAlign("§")"#;
    let names = labels(usage, false);
    assert_eq!(names, ["leading", "center", "trailing", "natural"]);
    for name in names {
        assert_eq!(warnings(&usage.replace('§', &name)), [""; 0], "{name}");
    }
    assert_eq!(warnings(&usage.replace('§', "unknown")).len(), 1);
    let transitions = offered(r#"Text("a").contentTransition("§")"#);
    assert_eq!(transitions.len(), 10);
}

#[test]
fn values_stay_out_of_other_strings() {
    for usage in [
        r#"Rect().blend(mode == "§" ? .multiply : .screen)"#,
        r#"Rect().cursor(kind != "§" ? "arrow" : "iBeam")"#,
        r#"Rect().blend(names["§"])"#,
        r#"Rect().blend(pick("§"))"#,
        r#"Rect().mask(image: "§")"#,
        r#"Text(blend("§"))"#,
    ] {
        assert_eq!(labels(usage, false), [""; 0], "{usage}");
    }
    let usage = r#"Rect().blend(mode == "a" ? "mult§" : "")"#;
    assert_eq!(labels(usage, false), ["multiply"]);
}

#[test]
fn a_caret_colour_offers_the_theme() {
    let field = "state code = \"\"\nTextField(\"\", text: $code)";
    let usage = format!("{field}.caretColor(.§)");
    assert_eq!(labels(&usage, false), ["accent", "text"]);
}

#[test]
fn the_choices_of_a_host_come_first() {
    for (usage, expected) in [
        (r#"Rect().blend("§")"#, "own"),
        (r#"Rect().hitShape("§")"#, "circle"),
    ] {
        let mut hints = theme(false);
        let choices = (vec!["own".to_owned()], "host".to_owned());
        hints.choices.insert("blend".into(), choices);
        let (_, items) = complete(usage, '§', hints);
        let first = items.as_list().unwrap()[0]
            .string("label")
            .map(str::to_owned);
        assert_eq!(first.as_deref(), Some(expected), "{usage}");
    }
}

#[test]
fn enum_comparison_does_not_override_subsequent_modifier_values() {
    let declarations =
        "enum Tab { all, unread }\nenum Size { small, large }\nstate tab: Tab = .all\n";
    for (usage, expected) in [
        (
            r#"Text("").color(tab == .all ? .ac§cent : .text)"#,
            "accent",
        ),
        (r#"Text("").color(tab != .all ? .accent : .te§xt)"#, "text"),
        (
            r#"VStack { if tab == .all { Text("").font(.ti§) } }"#,
            "title",
        ),
        (r#"VStack { if tab == .un§ { Text("") } }"#, "unread"),
        (r#"Text(tab != .al§l ? "" : "")"#, "all"),
        (
            r#"Text("").color(tab == .un§read ? .accent : .text)"#,
            "unread",
        ),
        (
            "VStack {\n    let size: Size = tab == .un§read ? .small : .large\n}",
            "unread",
        ),
        (
            "VStack {\n    let size: Size = tab == .all ? .sm§all : .large\n}",
            "small",
        ),
    ] {
        assert_eq!(
            labels(&format!("{declarations}{usage}"), true),
            [expected],
            "{usage}"
        );
    }
}

fn utf16_offset(source: &str, location: &Value) -> usize {
    let row = usize::try_from(location.integer("line").unwrap()).unwrap();
    let column = usize::try_from(location.integer("character").unwrap()).unwrap();
    let mut lines = source.split('\n');
    let prior: usize = (&mut lines)
        .take(row)
        .map(|line| line.encode_utf16().count() + 1)
        .sum();
    let line = lines.next().unwrap();
    assert!(column <= line.encode_utf16().count());
    prior + column
}

fn accept(label: &str, marked: &str) -> String {
    let (source, items) = complete(marked, '|', Hints::default());
    let edit = items
        .as_list()
        .unwrap()
        .iter()
        .find(|item| item.string("label") == Some(label))
        .unwrap_or_else(|| panic!("missing {label} in {marked}"))
        .field("textEdit");
    let range = edit.field("range");
    let start = utf16_offset(&source, range.field("start"));
    let end = utf16_offset(&source, range.field("end"));
    assert!(start <= end);
    let mut text = source.encode_utf16().collect::<Vec<_>>();
    text.splice(start..end, edit.string("newText").unwrap().encode_utf16());
    String::from_utf16(&text).unwrap()
}

#[test]
fn accepting_a_handler_keeps_the_block_behind_it() {
    for marked in [
        r#"Text("a").on|Tap { emit("tap") }"#,
        r#"Text("a").onTap| { emit("tap") }"#,
        r#"Text("a").on|Tap(exclusive: true) { emit("tap") }"#,
    ] {
        let source = marked.replace('|', "");
        assert_eq!(accept("onTap", marked), source);
        assert_eq!(
            accept("onDoubleTap", &marked.replace("onTap|", "on|Tap")),
            source.replace("onTap", "onDoubleTap")
        );
    }
    assert_eq!(
        accept("onTap", r#"Text("a").on|Tap"#),
        r#"Text("a").onTap {  }"#
    );
    assert_eq!(
        accept("after", r#"Text("a").onTap { aft| { emit("late") } }"#),
        r#"Text("a").onTap { after(0.3) { emit("late") } }"#
    );
}

#[test]
fn completing_an_import_alias_keeps_one_dot_before_the_member() {
    let source = |usage: &str| format!("import vec from \"loom:vec3\"\nText(str({usage}))");
    for name in ["v|", "ve|", "v|ec", "vec|"] {
        let marked = source(&format!("{name}.dot([1,2,3],[4,5,6])"));
        assert_eq!(
            accept("vec", &marked),
            source("vec.dot([1,2,3],[4,5,6])"),
            "{marked}"
        );
    }
    assert_eq!(accept("vec", &source("v|")), source("vec."));
    assert_eq!(accept("vec", &source("v|.")), source("vec."));
    assert_eq!(accept("vec", &source("v|scale.x")), source("vec.scale.x"));
}

#[test]
fn completing_a_library_or_a_type_qualifier_reuses_the_dot() {
    let library = "import text\nText(\"🙂\" + str(t|.measure(\"x\")))";
    assert_eq!(accept("text", library), library.replace("t|", "text"));
    let annotation = "import models from \"./models.loom\"\nstate filter: m|.Filter = .all";
    assert_eq!(
        accept("models", annotation),
        annotation.replace("m|", "models")
    );
}

#[test]
fn accepting_a_word_already_there_changes_nothing() {
    for (label, marked) in [
        ("Text", r#"Text| { Span("a") }"#),
        ("Button", r#"Butto|n { Text("a") }"#),
        (
            "Card",
            "component Card(title = \"\") { VStack { content } }\nCar|d { Text(\"a\") }",
        ),
        (
            "withAnimation",
            r#"Text("a").onTap { withAnim|ation { emit("tap") } }"#,
        ),
        ("return", "func one(x) { retur|n x }\nText(str(one(1)))"),
        ("state", "state| count = 1\nText(str(count))"),
    ] {
        assert_eq!(accept(label, marked), marked.replace('|', ""), "{marked}");
    }
}

#[test]
fn accepting_a_function_before_an_if_block_adds_arguments() {
    assert_eq!(
        accept(
            "isEmpty",
            "state list = []\nVStack { if isEmp| { Text(\"none\") } }"
        ),
        "state list = []\nVStack { if isEmpty() { Text(\"none\") } }"
    );
}

#[test]
fn accepting_a_quoted_choice_replaces_the_rest_of_the_value() {
    for marked in [
        r#"Text("a").textAlign("cen|ter")"#,
        r#"Text("a").textAlign("|leading")"#,
        r#"Text("a").textAlign("ce|")"#,
    ] {
        assert_eq!(
            accept("center", marked),
            r#"Text("a").textAlign("center")"#,
            "{marked}"
        );
    }
}

#[test]
fn a_color_label_offers_theme_colors_instead_of_alignments() {
    for marked in [
        r#"Text("a").shadow(color: .|)"#,
        r#"component Dot(color: Color) { Circle() }
VStack { Dot(color: .|) }"#,
    ] {
        let (_, items) = complete(marked, '|', theme(false));
        let labels: Vec<_> = items
            .as_list()
            .unwrap()
            .iter()
            .filter_map(|item| item.string("label"))
            .collect();
        assert!(!labels.is_empty() && !labels.contains(&"leading"), "{marked}: {labels:?}");
    }
}

#[test]
fn a_parameter_of_an_own_component_or_function_offers_its_values() {
    let head = concat!(
        "enum Kind { info, warn }\n",
        "component Tag(kind: Kind = .info, tint: color = .accent) { Text(\"x\") }\n",
        "func title(kind: Kind?) -> string { \"x\" }\n",
    );
    for body in ["Tag(kind: .§)", "Text(title(kind: .§))"] {
        assert_eq!(labels(&format!("{head}{body}"), false), ["info", "warn"], "{body}");
    }
    assert_eq!(labels(&format!("{head}Tag(tint: .§)"), false), ["accent", "text"]);
}
