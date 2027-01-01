#![forbid(unsafe_code)]

use loom_compiler::{Options, libraries::Libraries};
use loom_runtime::{
    access::AccessHost,
    controls::Point,
    display::{Grid, HostWallpaper},
    environment::Environment,
    identity::InstanceId,
    layout::{
        box_model::Size,
        engine::TextAnswer,
        page::{PageLayout, TextHost, TextItem},
        style::flag,
        tree::Kind,
    },
    model::{Frame, SlotId, Trust},
    page::{HostPlacement, Page, Surface},
    session::{Event, HostRows, Input, Session},
};

fn size(width: f64, height: f64) -> Size {
    Size { width, height }
}
fn rect(x: f64, y: f64, width: f64, height: f64) -> Frame {
    Frame { x, y, width, height }
}
const SCREEN: Size = Size { width: 300., height: 400. };

#[derive(Default)]
struct Album {
    sizes: Vec<(&'static str, Size)>,
    asked: Vec<String>,
    texts: Vec<String>,
}
impl AccessHost for Album {}
impl TextHost for Album {
    fn text(&mut self, item: TextItem<'_>, width: f64) -> TextAnswer {
        self.texts.push(item.text.into());
        let w = item.text.chars().count() as f64 * 7.;
        let size = if w <= width { size(w, 16.) } else { size(width, 16. * (w / width.max(1.)).ceil()) };
        TextAnswer { size, reusable: true }
    }

    fn text_baseline(&mut self, session: &Session<'_>, instance: u32) -> Option<f64> {
        (session.instances()[instance as usize].kind == Kind::Text as u8).then_some(12.)
    }

    fn image(&mut self, name: &str) -> Size {
        self.asked.push(name.into());
        self.sizes.iter().find(|(key, _)| *key == name).map_or(size(20., 20.), |(_, s)| *s)
    }
}

struct Scene {
    page: Box<Page<'static>>,
    album: Album,
}

impl Scene {
    fn open(source: &str, layout_session: bool) -> Self {
        let options = Options {
            trust: loom_compiler::Trust::App,
            prelude: None,
            libraries: &Libraries::standard(),
            resolver: None,
            source_id: None,
            lints: false,
            pixels: false,
        };
        let bytes = loom_compiler::compile(source, &options).unwrap().document.encoded().unwrap();
        let mut album = Album::default();
        let mut environment = Environment::default();
        environment.eager_rows = layout_session;
        let page = Page::prepare_hosted(
            &bytes,
            Trust::Untrusted,
            &[],
            None,
            &[],
            environment,
            Surface::default(),
            None,
            vec![],
            (HostWallpaper::Plain, 0),
            true,
            layout_session,
            layout_session,
            Default::default(),
            &mut album,
        )
        .unwrap();
        Self { page, album }
    }

    fn layout(source: &str, sizes: Vec<(&'static str, Size)>) -> Self {
        let mut scene = Self::open(source, true);
        scene.album.sizes = sizes;
        let instances = scene.page.session().instances();
        if let Some((at, rows)) = instances.iter().enumerate().find(|(_, item)| item.kind == Kind::ForEach as u8) {
            let count = instances.iter().filter(|item| item.parent == Some(at as u32)).count();
            assert_eq!(count, 1);
            scene.page.set_host_rows(vec![HostRows {
                node: rows.node.0,
                range: 0..count as u32,
                retained: vec![],
            }]);
        }
        scene.place(SCREEN);
        scene
    }

    fn place(&mut self, viewport: Size) {
        let surface = Surface { viewport, grid: Grid { factor: 1., backing: 2. }, ..Default::default() };
        let options = HostPlacement {
            curve: None,
            heights: vec![],
            holds_hidden_pages: false,
            resize: false,
            reflow: false,
            margin: 250.,
            least_pass_limit: 16384,
            measures_per_view: 64,
            fractional: false,
        };
        self.page.place_host_frames(&mut self.album, surface, options, &[], vec![], (false, 0, None)).unwrap();
    }

    fn set(&mut self, slot: u32, value: Input<'_>) {
        self.page.with_session(|s| s.step(&[Event::Set(SlotId(slot), value)])).unwrap();
    }

    fn tree(&self) -> &PageLayout {
        self.page.snapshot().unwrap().layout
    }

    fn find(&self, name: &str) -> u32 {
        let session = self.page.session();
        let i = (0..session.instances().len())
            .find(|&i| self.tree().instance_has_id(session, i as u32, name).unwrap())
            .unwrap();
        self.tree().element(i).unwrap()
    }

    fn tile(&self) -> InstanceId {
        let s = self.page.session();
        s.instances()
            .iter()
            .find(|item| {
                item.properties
                    .slice(s.properties())
                    .unwrap()
                    .iter()
                    .any(|p| p.key == 48 && s.values().text(p.value).unwrap() == "tile")
            })
            .unwrap()
            .identity
    }

    fn frame(&self, name: &str) -> Frame {
        self.tree().layout.tree.n(self.find(name)).frame
    }

    fn inside(&self, tile: InstanceId, id: &str) -> Frame {
        let child = self.find(id);
        let layout = self.tree();
        let instances = self.page.session().instances();
        let item = &instances[layout.instance(child).unwrap() as usize];
        let mut ancestors = std::iter::successors(item.parent, |&i| instances[i as usize].parent);
        assert!(ancestors.any(|i| instances[i as usize].identity == tile));
        layout.layout.tree.n(child).frame
    }

    fn frames(&self) -> Vec<Frame> {
        let tree = &self.tree().layout.tree;
        let mut stack = vec![self.tree().root()];
        let mut frames = vec![];
        while let Some(e) = stack.pop() {
            if tree.style(e).has(flag::HIDDEN) {
                continue;
            }
            frames.push(tree.n(e).frame);
            stack.extend(tree.children(e).iter().rev());
        }
        frames
    }

    fn probe(&mut self, id: InstanceId, proposal: Size, origin: Option<Point>) -> (Size, u8) {
        self.page.prepare_host_rows().unwrap();
        let (answer, _, _, range) =
            self.page.host_element(&mut self.album, Some(id), proposal, origin, false).unwrap();
        (answer, range)
    }
}

#[test]
fn known_boxes_place_pictures_without_asking_for_size() {
    for (source, expected) in [
        (
            r#"VStack(alignment: .leading) { ZStack { Image("photo").fillWidth().fillHeight().id("photo"); Text("0:42") }.frame(width: 120, height: 80).padding(4) }"#,
            rect(4., 4., 112., 72.),
        ),
        (
            r#"VStack(alignment: .leading) { ZStack { Image("photo").fillWidth().fillHeight().id("photo") }.frame(width: "infinity", height: 80) }"#,
            rect(0., 0., 300., 80.),
        ),
        (
            r#"VStack(alignment: .leading) { ZStack { Image("photo").fillWidth().fillHeight().id("photo") }.frame(width: "50%", height: 60) }"#,
            rect(0., 0., 150., 60.),
        ),
        (
            r#"VStack(alignment: .leading) { ZStack { Image("photo").fillWidth().fillHeight().id("photo") }.frame(height: 60).aspect(2) }"#,
            rect(0., 0., 120., 60.),
        ),
        (
            r#"VStack(alignment: .leading) { ZStack { ZStack { Rect().fillWidth().fillHeight(); Image("photo").fillWidth().fillHeight().id("photo") }.clip().fillWidth().fillHeight(); Text("0:42") }.frame(width: 120, height: 80) }"#,
            rect(0., 0., 120., 80.),
        ),
        (
            r#"VStack(alignment: .leading) { LazyGrid(columns: 3, spacing: 0) { for i in range(1) key i { ZStack { ZStack { Rect().fillWidth().fillHeight(); Image("photo").fillWidth().fillHeight().id("photo") }.clip().fillWidth().fillHeight(); Text("0:42") }.frame(width: "100%").aspect(1) } } }"#,
            rect(0., 0., 100., 100.),
        ),
    ] {
        let mut layouts = vec![];
        for natural in [size(0.5, 0.5), size(30., 90.), size(900., 700.)] {
            let scene = Scene::layout(source, vec![("photo", natural)]);
            assert_eq!(scene.frame("photo"), expected, "{source}");
            assert!(scene.album.asked.is_empty(), "{source}");
            layouts.push(scene.frames());
        }
        assert_eq!(layouts[1], layouts[0], "{source}");
        assert_eq!(layouts[2], layouts[0], "{source}");
    }
}

#[test]
fn duration_badge_is_measured_during_placement() {
    let mut scene = Scene::open(
        r#"
state duration = "0:42"
LazyGrid(columns: 3, spacing: 0) {
    for i in range(1) key i {
        ZStack(alignment: .bottomTrailing) {
            ZStack {
                Rect().fillWidth().fillHeight()
                Image("photo").fillWidth().fillHeight().id("photo")
            }.clip().fillWidth().fillHeight()
            HStack(spacing: 3) {
                Image("play.fill").frame(width: 7, height: 8)
                Text(duration).id("duration")
            }.padding(h: 6, v: 2).margin(5).id("badge")
        }.frame(width: "100%").aspect(1)
    }
}
"#,
        false,
    );
    let session = scene.page.session();
    let list = session.instances().iter().find(|i| session.lazy_rows(i.identity).is_some()).unwrap();
    let rows = || HostRows { node: list.node.0, range: 0..1, retained: vec![] };
    let window = rows();
    let held = rows();
    scene.page.project_changes(vec![window], Some(list.identity)).unwrap();
    scene.page.set_host_rows(vec![held]);
    let instances = scene.page.session().instances();
    let row = instances.iter().position(|i| i.row_index == Some(0)).unwrap();
    let tile = instances.iter().find(|i| i.parent == Some(row as u32)).unwrap().identity;
    let cell = 301. / 3.;
    assert_eq!(scene.probe(tile, size(cell, f64::INFINITY), None).0, size(100., 100.));
    assert!(scene.album.texts.is_empty());
    assert!(scene.album.asked.is_empty());
    let viewport = size(301., 200.);
    scene.place(viewport);
    assert!(!scene.album.texts.is_empty() && scene.album.texts.iter().all(|t| t == "0:42"));
    assert!(!scene.album.asked.iter().any(|n| n == "photo"));
    let tile_frame = |s: &Scene| {
        let at = s.page.session().instances().iter().position(|i| i.identity == tile).unwrap();
        s.tree().layout.tree.n(s.tree().element(at).unwrap()).frame
    };
    assert_eq!(tile_frame(&scene), rect(0., 0., cell, 100.));
    assert_eq!(scene.inside(tile, "photo"), rect(0., 0., cell, 100.));
    assert_eq!(scene.inside(tile, "badge"), rect(cell - 60. + 5., 75., 50., 20.));
    assert_eq!(scene.inside(tile, "duration"), rect(16., 2., 28., 16.));
    let count = scene.album.texts.len();
    scene.place(viewport);
    assert_eq!(scene.album.texts.len(), count);
    scene.set(0, Input::Text("12:04"));
    scene.place(viewport);
    assert!(scene.album.texts.iter().any(|t| t == "12:04"));
    let frame = tile_frame(&scene);
    assert_eq!(size(frame.width, frame.height), size(cell, 100.));
    assert_eq!(scene.inside(tile, "badge"), rect(cell - 67. + 5., 75., 57., 20.));
    assert_eq!(scene.inside(tile, "duration"), rect(16., 2., 35., 16.));
}

#[test]
fn percent_aspect_overlay_keeps_limits_and_margins() {
    let mut scene = Scene::open(
        r#"
VStack {
    ZStack {
        Image("photo").fillWidth().fillHeight().id("photo")
        Text("0:42")
    }.frame(width: "100%", minWidth: 100, maxWidth: 120, minHeight: 52, maxHeight: 56)
        .aspect(2).padding(3).margin(2).id("tile")
}
"#,
        false,
    );
    scene.page.prepare_host_rows().unwrap();
    let tile = scene.tile();
    let cases = [(91.75, size(104., 56.)), (109.75, size(113., 58.5)), (151.25, size(124., 60.))];
    for (width, expected) in cases {
        assert_eq!(scene.probe(tile, size(width, f64::INFINITY), None), (expected, 0));
    }
    let count = scene.tree().layout.measure_count;
    for (width, expected) in cases.into_iter().rev() {
        assert_eq!(scene.probe(tile, size(width, f64::INFINITY), None).0, expected);
    }
    assert_eq!(scene.tree().layout.measure_count, count);
    assert!(scene.album.texts.is_empty());
    let cell = size(109.75, 58.5);
    scene.probe(tile, cell, Some(Point { x: 0., y: 0. }));
    assert_eq!(scene.frame("tile"), rect(2., 2., 105.75, 54.5));
    assert_eq!(scene.inside(tile, "photo"), rect(3., 3., 99.75, 48.5));
    let count = scene.album.texts.len();
    scene.probe(tile, cell, Some(Point { x: 0., y: 0. }));
    assert_eq!(scene.album.texts.len(), count);
}

#[test]
fn percent_aspect_overlay_measures_content_without_width() {
    let mut scene = Scene::open(
        r#"
VStack {
    ZStack { Text("0:42") }.frame(width: "100%").aspect(2).id("tile")
}
"#,
        false,
    );
    scene.page.prepare_host_rows().unwrap();
    let tile = scene.tile();
    assert_eq!(scene.probe(tile, size(f64::INFINITY, 120.), None).0, size(28., 16.));
    assert_eq!(scene.album.texts, ["0:42"]);
}

#[test]
fn intrinsic_picture_size_is_used_when_needed() {
    for (source, expected) in [
        (r#"VStack(alignment: .leading) { Image("photo").id("photo") }"#, rect(0., 0., 900., 700.)),
        (
            r#"VStack(alignment: .leading) { ZStack { Image("photo").fillWidth().fillHeight().id("photo") } }"#,
            rect(0., 0., 900., 700.),
        ),
        (
            r#"VStack(alignment: .leading) { ZStack { Image("photo").fillWidth().fillHeight().id("photo") }.frame(width: 120) }"#,
            rect(0., 0., 120., 700.),
        ),
        (
            r#"VStack(alignment: .leading) { ZStack { Image("photo").fillWidth().fillHeight().id("photo") }.frame(maxWidth: 120, maxHeight: 80) }"#,
            rect(0., 0., 120., 80.),
        ),
        (
            r#"VStack(alignment: .leading) { ZStack { ZStack { Rect(); Image("photo").fillWidth().fillHeight().id("photo") }.fillWidth().fillHeight() }.frame(width: 120) }"#,
            rect(0., 0., 120., 700.),
        ),
        (
            r#"VStack(alignment: .leading) { ZStack { ZStack { Rect(); Image("photo").id("photo") }.fillWidth().fillHeight() }.frame(width: 120, height: 80) }"#,
            rect(0., 0., 900., 700.),
        ),
        (
            r#"VStack(alignment: .leading) { ZStack { ZStack { Image("photo").fillWidth().fillHeight().id("photo") }.fillWidth() }.frame(width: 120, height: 80) }"#,
            rect(0., 0., 120., 700.),
        ),
    ] {
        let scene = Scene::layout(source, vec![("photo", size(900., 700.))]);
        assert_eq!(scene.frame("photo"), expected, "{source}");
        assert!(!scene.album.asked.is_empty(), "{source}");
    }
}

#[test]
fn photo_keeps_arrived_size_through_caption_and_window_changes() {
    let mut scene = Scene::layout(
        r#"
state caption = "caption"
VStack(alignment: .leading, justify: "start") {
    ZStack { Image("photo").fillWidth().fillHeight().id("photo"); Text(caption) }.frame(width: "100%")
}
"#,
        vec![("photo", size(20., 20.))],
    );
    assert_eq!(scene.frame("photo"), rect(0., 0., 300., 20.));
    scene.album.sizes = vec![("photo", size(120., 90.))];
    scene.place(size(150., 400.));
    assert_eq!(scene.frame("photo"), rect(0., 0., 150., 90.));
    scene.set(0, Input::Text("another caption"));
    scene.place(size(150., 400.));
    scene.place(SCREEN);
    assert_eq!(scene.frame("photo"), rect(0., 0., 300., 90.));
}

#[test]
fn only_the_caption_over_a_filled_tile_is_remeasured() {
    let mut scene = Scene::layout(
        r#"
state caption = "one"
VStack(alignment: .leading) {
    ZStack {
        ZStack { Image("photo").fillWidth().fillHeight().id("photo"); Text(caption).id("caption") }.fillWidth().fillHeight()
    }.frame(width: 200, height: 100)
}
"#,
        vec![("photo", size(900., 700.))],
    );
    assert_eq!(scene.frame("photo"), rect(0., 0., 200., 100.));
    let settled = scene.tree().layout.arrange_count;
    scene.set(0, Input::Text("two"));
    scene.place(SCREEN);
    assert_eq!(scene.tree().layout.arrange_count, settled);
    assert_eq!(scene.frame("caption"), rect(89., 42., 21., 16.));
}

#[test]
fn a_box_that_loses_its_size_asks_for_the_picture() {
    let mut scene = Scene::layout(
        r#"
state fixed = true
state name = "small"
VStack(alignment: .leading, justify: "start") {
    ZStack { Image(name).fillWidth().fillHeight().id("photo"); Text("caption") }.frame(width: fixed ? 300 : nil, height: fixed ? 60 : nil)
    Text("below").id("below")
}
"#,
        vec![("small", size(40., 30.)), ("large", size(500., 200.))],
    );
    assert!(scene.album.asked.is_empty());
    assert_eq!(scene.frame("below").y, 68.);
    scene.set(1, Input::Text("large"));
    scene.place(SCREEN);
    assert!(scene.album.asked.is_empty());
    assert_eq!(scene.frame("photo"), rect(0., 0., 300., 60.));
    scene.set(0, Input::Bool(false));
    scene.place(SCREEN);
    assert!(!scene.album.asked.is_empty() && scene.album.asked.iter().all(|n| n == "large"));
    assert_eq!(scene.frame("photo"), rect(0., 0., 500., 200.));
    assert_eq!(scene.frame("below").y, 208.);
    scene.set(0, Input::Bool(true));
    scene.place(SCREEN);
    assert_eq!(scene.frame("photo"), rect(0., 0., 300., 60.));
    assert_eq!(scene.frame("below").y, 68.);
}
