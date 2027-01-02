#![forbid(unsafe_code)]

use loom_compiler::{Options, libraries::Libraries};
use loom_runtime::{
    access::AccessHost,
    display::{Grid, HostWallpaper},
    identity::InstanceId,
    layout::{
        box_model::Size,
        engine::TextAnswer,
        page::{TextHost, TextItem},
        tree::{Kind, Tree, bit},
    },
    model::{SlotId, Trust, Value},
    page::{HostPlacement, Page, Surface},
    session::{EvaluatedProperty, Event, Input, Session},
};
use std::collections::HashMap;

const SOURCE: &str = r#"state page = 0
state first = "short"
state second = "short"
Pager(selection: page) {
    ScrollView { VStack(spacing: 0) { HStack { Text(first) }; HStack { Text("below the first") } } }.id("one")
    ScrollView { VStack(spacing: 0) { HStack { Text(second) }; HStack { Text("below the second") } } }.id("two")
    ScrollView { VStack(spacing: 0) { HStack { Text(second) } } }.id("three")
}"#;

const LONG: &str = "one two three four five six seven eight nine ten eleven twelve";

#[derive(Default)]
struct Measurer {
    calls: usize,
    wrapped: HashMap<InstanceId, bool>,
}

impl AccessHost for Measurer {}

impl TextHost for Measurer {
    fn text(&mut self, item: TextItem<'_>, width: f64) -> TextAnswer {
        self.calls += 1;
        let mut lines = 1;
        let mut line = 0.;
        let mut widest: f64 = 0.;
        for word in item.text.split_whitespace() {
            let w = word.len() as f64 * 7.;
            if line == 0. {
                line = w;
            } else if line + 7. + w <= width {
                line += 7. + w;
            } else {
                widest = widest.max(line);
                if item.line_limit > 0 && lines >= item.line_limit {
                    line = 0.;
                    break;
                }
                lines += 1;
                line = w;
            }
        }
        TextAnswer {
            size: Size { width: widest.max(line).min(width).ceil(), height: lines as f64 * 17. },
            reusable: true,
        }
    }

    fn page_text(
        &mut self,
        item: TextItem<'_>,
        width: f64,
        session: &Session<'_>,
        _: &[EvaluatedProperty],
        _: Value,
        _: Option<bool>,
    ) -> TextAnswer {
        self.wrapped.insert(
            session.instances()[item.instance as usize].identity,
            item.text.len() as f64 * 7. > width,
        );
        self.text(item, width)
    }

    fn text_broke(&mut self, id: InstanceId) -> Option<bool> {
        self.wrapped.get(&id).copied()
    }

    fn first_baseline(&mut self, _: InstanceId) -> Option<f64> {
        Some(14.)
    }

    fn image(&mut self, _: &str) -> Size {
        Size { width: 20., height: 20. }
    }
}

struct Pager {
    page: Box<Page<'static>>,
    host: Measurer,
}

impl Pager {
    fn open(source: &str, width: f64) -> Self {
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
        let mut host = Measurer::default();
        let page = Page::prepare_hosted(
            &bytes,
            Trust::Untrusted,
            &[],
            None,
            &[],
            Default::default(),
            Surface::default(),
            None,
            vec![],
            (HostWallpaper::Plain, 0),
            true,
            true,
            true,
            Default::default(),
            &mut host,
        )
        .unwrap();
        let mut pager = Self { page, host };
        pager.place(width);
        pager
    }

    fn set(&mut self, slot: u32, value: Input<'_>) {
        self.page.with_session(|s| s.step(&[Event::Set(SlotId(slot), value)])).unwrap();
    }

    fn place(&mut self, width: f64) {
        let surface = Surface {
            viewport: Size { width, height: 200. },
            grid: Grid { factor: 1., backing: 2. },
            ..Surface::default()
        };
        let options = HostPlacement {
            curve: None,
            heights: vec![],
            holds_hidden_pages: true,
            resize: false,
            reflow: false,
            margin: 250.,
            least_pass_limit: 16_384,
            measures_per_view: 64,
            fractional: false,
        };
        self.page.place_host_frames(&mut self.host, surface, options, &[], vec![], (false, 0, None)).unwrap();
    }

    fn tree(&self) -> &Tree {
        &self.page.snapshot().unwrap().layout.layout.tree
    }

    fn scroll(&self, index: usize) -> u32 {
        let root = self.page.snapshot().unwrap().layout.root();
        let tree = self.tree();
        assert!(tree.is_pager(root));
        let page = tree.children(root)[index];
        assert_eq!(tree.n(page).kind, Kind::Scroll);
        page
    }
}

#[test]
fn a_hidden_page_waits_to_measure_until_selected() {
    let mut pager = Pager::open(SOURCE, 120.);
    let second = pager.scroll(1);
    let calls = pager.host.calls;
    for i in 0..20 {
        pager.set(2, Input::Text(&format!("{LONG} {i}")));
        pager.place(120.);
    }
    assert_eq!(pager.host.calls, calls);
    assert_eq!(pager.scroll(1), second);
    assert_eq!(pager.tree().content(second).height, 0.);
    assert!(!pager.tree().n(second).has(bit::MEASURED));

    pager.set(0, Input::Int(1));
    pager.place(120.);
    assert_eq!(pager.scroll(1), second);
    let tree = pager.tree();
    let grown = tree.content(second).height;
    assert!(grown > 0.);
    let stacks = tree.children(tree.children(second)[0]);
    let frames = [0, 1].map(|i| {
        let text = tree.children(stacks[i])[0];
        assert_eq!(tree.n(text).kind, Kind::Text);
        tree.n(tree.host(text).unwrap()).frame
    });
    assert_eq!(frames[1].y, frames[0].y + frames[0].height);

    pager.set(2, Input::Text("short"));
    pager.place(120.);
    assert_eq!(pager.scroll(1), second);
    assert!(pager.tree().content(second).height < grown);
}

#[test]
fn selecting_another_page_also_lays_out_the_changed_leaving_page() {
    let mut pager = Pager::open(SOURCE, 120.);
    let first = pager.scroll(0);
    let before = pager.tree().content(first).height;
    pager.set(1, Input::Text(LONG));
    pager.set(0, Input::Int(1));
    pager.place(120.);
    assert_eq!(pager.scroll(0), first);
    assert!(pager.tree().content(first).height > before);
}

#[test]
fn a_page_loads_more_only_while_selected() {
    let mut pager = Pager::open(r#"
        state page = 0
        state rows = 40
        Pager(selection: page) {
            Text("First")
            ScrollView {
                VStack(spacing: 0) { for i in range(rows) key i { Rect().frame(height: 40) } }
            }.loadMore(id: "items", threshold: 60, token: rows)
        }
    "#, 240.);
    let mut requests = |page, rows| {
        pager.page.with_session(|s| s.step(&[
            Event::Set(SlotId(0), Input::Int(page)),
            Event::Set(SlotId(1), Input::Int(rows)),
        ])).unwrap();
        pager.place(240.);
        pager.page.keep_page(0, -1).unwrap();
        pager.page.host_load_more().unwrap()
    };
    assert!(requests(0, 40).is_empty());
    assert!(requests(1, 40).is_empty());
    assert_eq!(requests(1, 2), ["items"]);
    assert!(requests(0, 2).is_empty());
    assert!(requests(0, 3).is_empty());
    assert_eq!(requests(1, 3), ["items"]);
}
