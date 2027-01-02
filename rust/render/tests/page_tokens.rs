#![forbid(unsafe_code)]
use loom_compiler::{Options, libraries::Libraries};
use loom_runtime::{
    access::AccessHost,
    display::{Op, Rgba, Theme},
    layout::{
        box_model::Size,
        engine::TextAnswer,
        page::{TextHost, TextItem},
    },
    model::{SlotId, Trust},
    page::{Page, Surface},
    session::{Event, Input},
};

struct Host;

impl AccessHost for Host {}
impl TextHost for Host {
    fn text(&mut self, _: TextItem<'_>, _: f64) -> TextAnswer {
        TextAnswer {
            size: Size::default(),
            reusable: true,
        }
    }

    fn image(&mut self, _: &str) -> Size {
        Size::default()
    }
}

fn compiled(source: &str, libraries: &Libraries) -> Vec<u8> {
    let options = Options {
        trust: loom_compiler::Trust::App,
        prelude: None,
        libraries,
        resolver: None,
        source_id: None,
        lints: false,
        pixels: false,
    };
    let compiled = loom_compiler::compile(source, &options)
        .unwrap_or_else(|error| panic!("{error:?}\n{source}"));
    compiled.document.encoded().unwrap()
}

fn open(source: &str, initial: &[(SlotId, Input<'_>)], surface: Surface) -> Page<'static> {
    let bytes = compiled(source, &Libraries::standard());
    Page::open_owned(&bytes, Trust::App, initial, &[], surface, &mut Host).unwrap()
}

fn worn(meta: &str, names: [&str; 2]) -> [Rgba; 2] {
    let page = open(&format!("{meta}\nText(\"page\")"), &[], Surface::default());
    names.map(|name| page.snapshot().unwrap().layout.theme.token(name))
}

#[test]
fn the_tokens_of_a_page_keep_their_order_and_leave_out_what_is_no_color() {
    let names = ["accent", "surface"];
    let plain = worn("", names);
    for bad in [r#""nope@""#, r#""clear""#, r#""none""#, "4", "nil"] {
        let tokens = format!(r##"["accent": "#ff0000", "surface": {bad}]"##);
        let found = worn(&format!("meta tokens = {tokens}"), names);
        assert_eq!(found, [[1., 0., 0., 1.], plain[1]], "{bad}");
        let state = format!(
            "{}\nstate palette = {tokens}",
            r##"meta tokens = ["accent": "#0000ff"]
meta tokensState = "palette""##
        );
        assert_eq!(worn(&state, names), found, "{bad}");
    }
    let empty = "meta tokens = [\"accent\": \"red\"]\nmeta tokensState = \"palette\"\nstate palette = [\"accent\": \"#00ff00\"]";
    assert_eq!(worn(empty, names)[0], [0., 1., 0., 1.]);
    assert_eq!(
        worn(
            "meta tokens = []\nmeta tokensState = \"palette\"\nstate palette = nil",
            names
        ),
        plain
    );
}

const PALETTE_PAGE: &str = r#"meta tokens = ["listGray": "secondary", "surface": "accent"]
meta tokensState = "palette"
state palette = [:]
state kind = ""
func tokensFor(k) = k == "call" ? ["surface": "background", "text": "white", "accentSelect": "mix(accent,black,0.15)"] : [:]
on change(name) {
    if name == "kind" { palette = tokensFor(kind) }
}
on paint(hex) { palette = ["card": hex] }
VStack(spacing: 0) {
    Rect().frame(width: 20, height: 20).fill(.listGray).id("gray")
    Rect().frame(width: 20, height: 20).fill(.surface).id("surface")
    Rect().frame(width: 20, height: 20).fill(.card).id("card")
    Rect().frame(width: 20, height: 20).fill(.accentSelect).id("select")
}"#;

fn surface(dark: bool) -> Surface {
    Surface { viewport: Size { width: 100., height: 100. }, dark, ..Surface::default() }
}

fn fill(page: &Page<'_>, id: &str) -> Rgba {
    let shown = page.snapshot().unwrap();
    let (at, _) = shown.display.layers.iter().enumerate()
        .find(|(_, layer)| shown.layout.id(shown.session, layer.element) == id)
        .unwrap_or_else(|| panic!("no layer for {id}"));
    shown.display.ops(at).iter().find_map(|op| match op {
        Op::Fill { color, .. } | Op::Corners { color, .. } => Some(*color),
        _ => None,
    }).unwrap_or_else(|| panic!("no fill for {id}"))
}

#[test]
fn the_first_frame_uses_the_initial_palette_over_the_document_tokens() {
    let initial = [(SlotId(0), Input::Record(&[("surface", Input::Text("red"))]))];
    let page = open(PALETTE_PAGE, &initial, surface(true));
    let dark = Theme::standard(true);
    assert_eq!(fill(&page, "surface"), dark.token("red"));
    assert_eq!(fill(&page, "gray"), dark.token("secondary"));
    assert_eq!(page.snapshot().unwrap().session.theme(true).token("surface"), dark.token("surface"));
}

#[test]
fn changing_the_palette_then_the_theme_recolours_the_same_page() {
    let mut page = open(PALETTE_PAGE, &[], surface(false));
    let day = Theme::standard(false);
    let dark = Theme::standard(true);
    let paint = |page: &mut Page<'_>, color, dark| {
        page.step(&[Event::Handler("paint", &[Input::Text(color)])], &[], surface(dark), &mut Host).unwrap();
    };
    assert_eq!(fill(&page, "surface"), day.token("accent"));
    assert_eq!(fill(&page, "card"), day.token("card"));
    paint(&mut page, "#123456", false);
    let literal = [0x12, 0x34, 0x56, 0xff].map(|b| f64::from(b) / 255.);
    assert_eq!(fill(&page, "card"), literal);
    assert_eq!(fill(&page, "surface"), day.token("accent"));
    page.step(&[], &[], surface(true), &mut Host).unwrap();
    assert_eq!(fill(&page, "card"), literal);
    assert_eq!(fill(&page, "surface"), dark.token("accent"));
    assert_eq!(page.snapshot().unwrap().session.theme(true).token("card"), dark.token("card"));
    paint(&mut page, "nope@", true);
    assert_eq!(fill(&page, "card"), dark.token("card"));
}

#[test]
fn document_tokens_override_the_live_page_without_altering_the_host_theme() {
    let source = r#"meta tokens = ["listGray": "secondary", "highlight": "background@0.25", "accent": "red", "broken": "nope@"]
VStack(spacing: 0) {
    Rect().frame(width: 20, height: 20).fill(.listGray).id("gray")
    Rect().frame(width: 20, height: 20).fill(.highlight).id("highlight")
    Rect().frame(width: 20, height: 20).fill(.accent).id("accent")
}"#;
    let day = Theme::standard(false);
    let dark = Theme::standard(true);
    let highlight = |theme: &Theme| {
        let mut color = theme.token("background");
        color[3] *= 0.25;
        color
    };
    let mut page = open(source, &[], surface(false));
    assert_eq!(fill(&page, "gray"), day.token("secondary"));
    assert_eq!(fill(&page, "highlight"), highlight(&day));
    assert_eq!(fill(&page, "accent"), day.token("red"));
    let shown = page.snapshot().unwrap();
    let host = shown.session.theme(false);
    assert_eq!(host.resolve_color("listGray"), None);
    assert_eq!(host.token("accent"), day.token("accent"));
    assert_eq!(shown.layout.theme.resolve_color("broken"), None);

    page.step(&[], &[], surface(true), &mut Host).unwrap();
    assert_eq!(fill(&page, "gray"), dark.token("secondary"));
    assert_eq!(fill(&page, "highlight"), highlight(&dark));
    assert_eq!(fill(&page, "accent"), dark.token("red"));
    assert_eq!(page.snapshot().unwrap().session.theme(true).token("accent"), dark.token("accent"));
}

#[test]
fn document_token_values_use_the_host_theme_not_the_other_overrides() {
    let source = r#"meta tokens = ["secondary": "red", "listGray": "secondary"]
Rect().frame(width: 20, height: 20).fill(.listGray).id("gray")"#;
    let day = Theme::standard(false);
    let page = open(source, &[], surface(false));
    assert_eq!(fill(&page, "gray"), day.token("secondary"));
    assert_eq!(page.snapshot().unwrap().layout.theme.token("secondary"), day.token("red"));
}

#[test]
fn a_synchronous_source_recolours_the_first_drawn_frame() {
    use loom_compiler::libraries::Library;
    use loom_runtime::{
        display::HostWallpaper,
        environment::Environment,
        host::{Binding, Kind, SourceHost},
        model::Value,
        values::{Result, Values},
    };
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct Probe(AtomicUsize);
    impl SourceHost for Probe {
        fn initial(&self, name: &str, _: Values<'_>, args: &[Value]) -> Result<Option<Input<'_>>> {
            assert_eq!(name, "probe.kind");
            assert!(args.is_empty());
            self.0.fetch_add(1, Ordering::Relaxed);
            Ok(Some(Input::Text("call")))
        }
    }

    let mut libraries = Libraries::standard();
    libraries.declare(Library::from_json(
        r#"{"name":"probe","functions":[{"name":"kind","kind":"source","access":"app"}]}"#,
    ).unwrap());
    let source = PALETTE_PAGE.replace(r#"state kind = """#, "import probe\nstate kind = \"\" from probe.kind()");
    let probe = Probe(AtomicUsize::new(0));
    let binding = Binding {
        name: "probe.kind", kind: Kind::Source, access: Trust::App,
        min_arguments: 0, max_arguments: 0, replies: &[],
    };
    let mut page = Page::prepare_hosted(
        &compiled(&source, &libraries), Trust::App, &[(SlotId(1), Input::Text(""))], None, &[binding],
        Environment::default().with_source_host(&probe), surface(true), None, vec![],
        (HostWallpaper::Plain, 0), true, false, false, Default::default(), &mut Host,
    ).unwrap();
    page.set_scene_only(false);
    assert_eq!(probe.0.load(Ordering::Relaxed), 0);
    assert!(page.snapshot().unwrap().display.layers.is_empty());
    page.activate_sources(surface(true), &mut Host).unwrap();
    assert_eq!(probe.0.load(Ordering::Relaxed), 1);
    let dark = Theme::standard(true);
    assert_eq!(fill(&page, "surface"), dark.token("background"));
    assert_eq!(fill(&page, "select"), dark.resolve_color("mix(accent,black,0.15)").unwrap());
    assert_eq!(fill(&page, "gray"), dark.token("secondary"));
}
