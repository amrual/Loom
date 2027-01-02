#![forbid(unsafe_code)]

use loom_compiler::{Options, libraries::Libraries};
use loom_runtime::access::AccessHost;
use loom_runtime::display::{Grid, HostWallpaper};
use loom_runtime::identity::InstanceId;
use loom_runtime::layout::box_model::Size;
use loom_runtime::layout::engine::TextAnswer;
use loom_runtime::layout::page::{TextHost, TextItem};
use loom_runtime::letters::characters;
use loom_runtime::model::{Frame, SlotId, Trust, Value};
use loom_runtime::page::{HostPlacement, Page, Surface};
use loom_runtime::session::{EvaluatedProperty, Event, Input, Session};

enum Measure {
    Words,
    CachedWords,
    Baseline(std::collections::HashMap<InstanceId, (f64, usize)>),
    ExactWrap,
    Fractional,
    Wrapping,
    Widening(f64),
    Fixed,
}

struct Host {
    measure: Measure,
    calls: usize,
    widths: Vec<f64>,
    breaks: Option<(InstanceId, bool)>,
}

fn words(text: &str, width: f64, advance: f64) -> Size {
    let (mut widest, mut line, mut lines) = (0_f64, 0., 1.);
    for word in text.split(' ').filter(|word| !word.is_empty()) {
        let w = characters(word).count() as f64 * advance;
        if line == 0. {
            line = w;
        } else if line + advance + w <= width {
            line += advance + w;
        } else {
            widest = widest.max(line);
            lines += 1.;
            line = w;
        }
    }
    Size {
        width: widest.max(line).min(width).ceil(),
        height: lines * 17.,
    }
}

impl AccessHost for Host {}

impl TextHost for Host {
    fn page_text(
        &mut self,
        item: TextItem<'_>,
        width: f64,
        session: &Session<'_>,
        props: &[EvaluatedProperty],
        _: Value,
        breaks: Option<bool>,
    ) -> TextAnswer {
        if let Measure::Baseline(metrics) = &mut self.measure {
            let id = session.instances()[item.instance as usize].identity;
            let font = props.iter().find(|p| p.key == loom_compiler::PropKey::FontSize as u16)
                .and_then(|p| session.values().double(p.value)).unwrap_or(10.);
            metrics.entry(id).or_insert((font, 0));
            let size = Size { width: characters(item.text).count() as f64 * font / 2., height: font * 1.25 };
            return TextAnswer { size, reusable: true };
        }
        self.breaks = match breaks {
            Some(true) if matches!(self.measure, Measure::Words) => {
                Some((session.instances()[item.instance as usize].identity, false))
            }
            _ => None,
        };
        self.styled_text(item, width, session.values(), props)
    }

    fn text(&mut self, item: TextItem<'_>, limit: f64) -> TextAnswer {
        self.calls += 1;
        if matches!(self.measure, Measure::Wrapping | Measure::Widening(_)) {
            self.widths.push(limit);
        }
        let count = characters(item.text).count();
        let width = count as f64 * 7.;
        let size = match self.measure {
            Measure::Baseline(_) => unreachable!(),
            Measure::ExactWrap if width > limit && limit > 0. => Size { width: limit, height: 16. * (width / limit).ceil() },
            Measure::ExactWrap => Size { width, height: 16. },
            Measure::Fractional => {
                let width = item.text.len() as f64 * 7.25;
                Size { width: width.min(limit), height: 13.5 * (width / limit.max(1.)).ceil().max(1.) }
            }
            Measure::CachedWords => words(item.text, limit, 6.5),
            Measure::Words => {
                if let Some((_, broke)) = &mut self.breaks {
                    *broke = words(item.text, f64::INFINITY, 7.).width > limit;
                }
                words(item.text, limit, 7.)
            }
            Measure::Wrapping if width > limit => Size {
                width: limit - 1.,
                height: 16. * (width / limit).ceil(),
            },
            Measure::Wrapping => Size { width, height: 16. },
            Measure::Widening(step) => Size {
                width: step.min(limit),
                height: count.div_ceil(40).max(1) as f64 * 16.,
            },
            Measure::Fixed => Size {
                width: width.max(8.).min(limit),
                height: (width.max(8.) / limit.max(1.)).ceil().max(1.) * 18.,
            },
        };
        TextAnswer {
            size,
            reusable: true,
        }
    }

    fn text_broke(&mut self, id: InstanceId) -> Option<bool> {
        self.breaks
            .filter(|&(known, _)| known == id)
            .map(|(_, broke)| broke)
    }

    fn first_baseline(&mut self, id: InstanceId) -> Option<f64> {
        if let Measure::Baseline(metrics) = &mut self.measure {
            let (font, reads) = metrics.get_mut(&id).unwrap();
            *reads += 1;
            return Some(*font);
        }
        matches!(self.measure, Measure::Words | Measure::Fixed).then_some(14.)
    }

    fn image(&mut self, _: &str) -> Size {
        unreachable!()
    }
}

fn compile(source: &str) -> Vec<u8> {
    loom_compiler::compile(
        source,
        &Options {
            trust: loom_compiler::Trust::App,
            prelude: None,
            libraries: &Libraries::standard(),
            resolver: None,
            source_id: None,
            lints: false,
            pixels: false,
        },
    )
    .unwrap()
    .document
    .encoded()
    .unwrap()
}

struct Layout {
    page: Box<Page<'static>>,
    host: Host,
    least_pass_limit: usize,
    measures_per_view: usize,
}

impl Layout {
    fn open(bytes: &[u8], trust: Trust, measure: Measure, initial: Option<Input<'_>>) -> Self {
        let mut host = Host {
            measure,
            calls: 0,
            widths: Vec::new(),
            breaks: None,
        };
        let initial = initial.map(|value| (SlotId(0), value));
        let mut page = Page::prepare_hosted(
            bytes,
            trust,
            initial.as_slice(),
            None,
            &[],
            Default::default(),
            Surface::default(),
            None,
            Vec::new(),
            (HostWallpaper::Plain, 0),
            true,
            false,
            false,
            Default::default(),
            &mut host,
        )
        .unwrap();
        page.with_session(|s| s.step_at(0., Vec::new(), false, false, false))
            .unwrap();
        Self {
            page,
            host,
            least_pass_limit: 16_384,
            measures_per_view: 64,
        }
    }

    fn set(&mut self, value: Input<'_>) {
        self.page
            .with_session(|s| s.step(&[Event::Set(SlotId(0), value)]))
            .unwrap();
    }

    fn place(&mut self, width: f64, height: f64) {
        let surface = Surface {
            viewport: Size { width, height },
            grid: Grid {
                factor: 1.,
                backing: 2.,
            },
            ..Surface::default()
        };
        let options = HostPlacement {
            heights: Vec::new(),
            curve: None,
            holds_hidden_pages: false,
            resize: false,
            reflow: false,
            fractional: false,
            margin: 250.,
            least_pass_limit: self.least_pass_limit,
            measures_per_view: self.measures_per_view,
        };
        self.page
            .place_host_frames(
                &mut self.host,
                surface,
                options,
                &[],
                Vec::new(),
                (false, 0, None),
            )
            .unwrap();
    }

    fn measured(&self) -> usize {
        self.page.snapshot().unwrap().layout.layout.measure_count
    }

    fn named_frame(&self, name: &str) -> Frame {
        let at = self.page.named_instance(name).unwrap();
        let layout = self.page.snapshot().unwrap().layout;
        layout
            .layout
            .tree
            .n(layout.element(at as usize).unwrap())
            .frame
    }

    fn frames(&self) -> Vec<Frame> {
        let snapshot = self.page.snapshot().unwrap();
        let layout = snapshot.layout;
        (0..snapshot.session.instances().len())
            .map(|i| layout.layout.tree.n(layout.element(i).unwrap()).frame)
            .collect()
    }
}

#[test]
fn deeply_nested_views_take_a_bounded_number_of_measurements() {
    for levels in [12, 48] {
        let mut view =
            r#"Text("some words that need several lines in a narrow column")"#.to_owned();
        for level in (0..levels).rev() {
            view = if level % 2 == 0 {
                format!("HStack(align: .firstBaseline) {{\n{view}\nText(\"b\")\n}}.margin(2)")
            } else {
                format!("HStack {{\n{view}\nText(\"some more words\")\n}}.frame(maxWidth: 300)")
            };
        }
        let mut layout = Layout::open(&compile(&view), Trust::Untrusted, Measure::Words, None);
        layout.place(390., 800.);
        let views = layout.page.snapshot().unwrap().session.instances().len();
        let measured = layout.measured();
        assert!(
            measured <= 16_384.max(64 * views) + 2 * views,
            "{levels} levels took {measured} measurements"
        );
        layout.place(390., 800.);
        assert_eq!(layout.measured(), measured);
    }
}

#[test]
fn alternating_sizes_never_use_up_the_pass_limit() {
    let bytes = compile(
        r#"HStack {
    Text("a few words that need several lines")
    VStack { Text("some more words that need several lines").grow(1) Text("b") }.grow(1)
    Text("and the last words")
}"#,
    );
    let mut layout = Layout::open(&bytes, Trust::Untrusted, Measure::Words, None);
    layout.least_pass_limit = 60;
    layout.measures_per_view = 0;
    for round in 0..150 {
        let width = [120., 200., 280.][round % 3];
        layout.place(width, 400.);
        let mut fresh = Layout::open(&bytes, Trust::Untrusted, Measure::Words, None);
        fresh.place(width, 400.);
        assert_eq!(layout.frames(), fresh.frames(), "round {round}");
    }
    assert!(layout.measured() > 60);
}

#[test]
fn growing_text_is_shaped_at_its_widest_size_first() {
    let bytes = compile(
        r#"state answer = ""
VStack(alignment: .leading, spacing: 0) {
    Text(answer)
    Rect().frame(height: 10)
}"#,
    );
    let mut layout = Layout::open(&bytes, Trust::App, Measure::Wrapping, None);
    for words in [31, 32, 40] {
        layout.host.widths.clear();
        layout.set(Input::Text(&"word ".repeat(words)));
        layout.place(200., 1000.);
        if words > 31 {
            let widths = &layout.host.widths;
            assert_eq!(widths.first(), Some(&200.), "{words} words: {widths:?}");
            assert!(widths.contains(&199.), "{words} words: {widths:?}");
        }
    }
}

#[test]
fn growing_text_inside_a_max_width_container_skips_stale_narrow_width() {
    let bytes = compile(
        r#"state answer = ""
HStack(spacing: 8, alignment: .bottom) {
    Rect().frame(width: 34, height: 34)
    VStack(spacing: 6, alignment: .leading) {
        Text(answer)
        Rect().frame(width: 21, height: 5)
    }.padding(h: 12, v: 8).frame(maxWidth: 380)
    Spacer()
}.padding(h: 12, v: 4)"#,
    );
    let mut layout = Layout::open(&bytes, Trust::App, Measure::Widening(340.), None);
    let mut previous = None;
    for (count, width) in [(120, 340.), (160, 348.), (200, 354.), (240, 356.)] {
        let text = "a".repeat(count);
        layout.host.widths.clear();
        layout.host.measure = Measure::Widening(width);
        layout.set(Input::Text(&text));
        layout.place(520., 1000.);
        let mut fresh = Layout::open(
            &bytes,
            Trust::App,
            Measure::Widening(width),
            Some(Input::Text(&text)),
        );
        fresh.place(520., 1000.);
        assert_eq!(layout.frames(), fresh.frames());
        if let Some(stale) = previous {
            let widths = &layout.host.widths;
            assert_eq!(widths.first(), Some(&356.), "{count}: {widths:?}");
            assert!(
                !widths.contains(&stale),
                "{count}, stale {stale}: {widths:?}"
            );
        }
        previous = Some(width);
    }
}

#[test]
fn max_width_clamping_reuses_measurement_in_an_hstack() {
    let bytes = compile(
        r#"state wide = true
ScrollView {
    HStack(spacing: 8) {
        Rect().frame(width: 34, height: 34)
        VStack(spacing: 4, alignment: .leading) {
            Text(wide ? "one two three four five six seven eight nine ten eleven twelve thirteen fourteen fifteen" : "short")
            Rect().frame(height: 10)
        }.padding(h: 12, v: 8).frame(maxWidth: 380).id("bubble")
        Spacer()
    }
}"#,
    );
    let mut layout = Layout::open(&bytes, Trust::App, Measure::Words, None);
    layout.place(520., 600.);
    let bubble = layout.page.named_instance("bubble").unwrap() as usize;
    let frame = layout.named_frame("bubble");
    assert_eq!(frame.width, 380.);
    let measured = layout.measured();
    let calls = layout.host.calls;
    let identity = layout.page.snapshot().unwrap().session.instances()[bubble].identity;
    for width in [380., 450.] {
        let proposal = Size {
            width,
            height: f64::INFINITY,
        };
        let (actual, ..) = layout
            .page
            .host_element(&mut layout.host, Some(identity), proposal, None, false)
            .unwrap();
        assert_eq!(
            actual,
            Size {
                width: frame.width,
                height: frame.height
            }
        );
    }
    assert_eq!(layout.measured(), measured);
    assert_eq!(layout.host.calls, calls);
    for wide in [false, true] {
        layout.set(Input::Bool(wide));
        layout.place(520., 600.);
        let mut fresh = Layout::open(&bytes, Trust::App, Measure::Words, Some(Input::Bool(wide)));
        fresh.place(520., 600.);
        assert_eq!(layout.named_frame("bubble"), fresh.named_frame("bubble"));
    }
}

#[test]
fn shrink_order_and_baseline_alignment_agree_across_repeated_layouts() {
    let bytes = compile(
        r#"state step = 0
VStack(spacing: 4) {
    HStack(spacing: 4, align: "firstBaseline") {
        Text("Alpha beta gamma delta").priority(step % 2 == 0 ? 1 : 0)
        Text("Epsilon zeta eta theta").priority(0)
        Text("Iota kappa lambda mu").priority(step % 2 == 0 ? 0 : 2)
        Text("Nu xi omicron pi").priority(1)
    }
    HStack(spacing: 4, align: "firstBaseline") {
        Text("Short")
        Text("Medium text line")
        Text("Another wide text item")
    }
}"#,
    );
    let mut layout = Layout::open(&bytes, Trust::Untrusted, Measure::Fixed, None);
    let mut frames = Vec::new();
    for step in 0..6 {
        if step > 0 {
            layout.set(Input::Int(step));
        }
        layout.place(220., 200.);
        frames.push(layout.frames().into_iter().skip(1).collect::<Vec<_>>());
    }
    assert_eq!(frames[0], frames[2]);
    assert_eq!(frames[2], frames[4]);
    assert_eq!(frames[1], frames[3]);
    assert_eq!(frames[3], frames[5]);
}

fn shown_rows(layout: &Layout) -> std::collections::BTreeMap<i64, Frame> {
    let snapshot = layout.page.snapshot().unwrap();
    let session = snapshot.session;
    let nodes = session.instances();
    let list = nodes
        .iter()
        .position(|item| session.lazy_rows(item.identity).is_some())
        .unwrap();
    let mut frames = std::collections::BTreeMap::new();
    for (i, item) in nodes.iter().enumerate() {
        if item.parent != Some(list as u32) {
            continue;
        }
        let locals = session.instance_locals(i as u32).unwrap();
        let index = session.values().integer(*locals.last().unwrap()).unwrap();
        let child = nodes.get(i + 1).unwrap();
        assert_eq!(child.parent, Some(i as u32));
        assert_eq!(child.kind, loom_runtime::layout::tree::Kind::HStack as u8);
        let element = snapshot.layout.element(i + 1).unwrap();
        let frame = snapshot.layout.layout.tree.n(element).frame;
        assert!(frames.insert(index, frame).is_none());
    }
    frames
}

#[test]
fn shown_rows_are_exact_again_after_a_pass_reached_the_limit() {
    let mut row = r#"Text("row \(i) with some words that need several lines")"#.to_owned();
    for level in (0..8).rev() {
        row = if level % 2 == 0 {
            format!("HStack(align: .firstBaseline) {{\n{row}\nText(\"b\")\n}}.margin(2)")
        } else {
            format!("HStack {{\n{row}\nText(\"some more words\")\n}}.frame(maxWidth: 300)")
        };
    }
    let bytes = compile(&format!(
        "ScrollView {{ List {{ for i in range(0, 200) {{\n{row}\n}} }} }}"
    ));
    let mut exact = Layout::open(&bytes, Trust::Untrusted, Measure::Words, None);
    let mut stopped = Layout::open(&bytes, Trust::Untrusted, Measure::Words, None);
    stopped.least_pass_limit = 200;
    stopped.measures_per_view = 0;
    exact.place(390., 800.);
    stopped.place(390., 800.);
    assert_ne!(shown_rows(&stopped)[&0], shown_rows(&exact)[&0]);
    stopped.least_pass_limit = isize::MAX as usize;
    exact.place(391., 800.);
    stopped.place(391., 800.);
    let expected = shown_rows(&exact);
    let found = shown_rows(&stopped);
    for i in 0..4 {
        assert_eq!(found[&i], expected[&i], "row {i}");
    }
}

fn proposal(layout: &mut Layout, size: Size, frames: Option<&mut [Frame]>) -> Size {
    let surface = Surface {
        grid: Grid {
            factor: 1.,
            backing: 2.,
        },
        ..Surface::default()
    };
    let mut settled = Vec::new();
    let answer = layout
        .page
        .measure_proposal(&mut layout.host, size, &surface, Some(&mut settled))
        .unwrap();
    let Some(frames) = frames else { return answer };
    let snapshot = layout.page.snapshot().unwrap();
    for (element, old) in settled {
        let frame = snapshot.layout.layout.tree.n(element).frame;
        if frame != old {
            frames[snapshot.layout.instance(element).unwrap() as usize] = frame;
        }
    }
    answer
}

#[test]
fn asking_for_many_sizes_never_uses_up_the_limit() {
    let bytes = compile(r#"VStack { Text("one two three four five six seven eight nine ten") }"#);
    let mut page = Layout::open(&bytes, Trust::Untrusted, Measure::Words, None);
    let mut limited = loom_runtime::layout::page::PageLayout::default();
    limited.layout.least_pass_limit = 20;
    limited.layout.measures_per_view = 0;
    let surface = Surface {
        grid: Grid {
            factor: 1.,
            backing: 2.,
        },
        ..Surface::default()
    };
    surface.apply_grid(&mut limited);
    let mut limited_host = Host {
        measure: Measure::Words,
        calls: 0,
        widths: Vec::new(),
        breaks: None,
    };
    for width in 40..=440 {
        let size = Size {
            width: f64::from(width),
            height: f64::INFINITY,
        };
        let mut fresh = Layout::open(&bytes, Trust::Untrusted, Measure::Words, None);
        let actual = proposal(&mut page, size, None);
        let expected = proposal(&mut fresh, size, None);
        assert_eq!(actual, expected, "width {width}");
        let root = limited
            .measure_root(page.page.session(), &mut limited_host, size)
            .unwrap();
        assert_eq!(root, expected, "limited width {width}");
    }
    assert!(page.measured() > 20);
    assert!(limited.layout.measure_count > 20);
}

#[test]
fn many_small_changes_never_use_up_the_limit() {
    let bytes = compile(
        r#"state count = 0
VStack {
    HStack {
        Rect().frame(width: 20 + count, height: 10)
        Text("some words that need several lines").grow(1)
    }.frame(width: 160, height: 90)
    Text("below")
}"#,
    );
    for only_sizes in [false, true] {
        let mut layout = Layout::open(&bytes, Trust::Untrusted, Measure::Words, None);
        layout.least_pass_limit = 30;
        layout.measures_per_view = 0;
        layout.place(390., 800.);
        let mut frames = layout.frames();
        for count in 1..=60 {
            layout.set(Input::Int(count));
            if only_sizes {
                proposal(
                    &mut layout,
                    Size {
                        width: 390.,
                        height: 800.,
                    },
                    Some(&mut frames),
                );
            } else {
                layout.place(390., 800.);
                frames = layout.frames();
            }
            let mut fresh = Layout::open(
                &bytes,
                Trust::Untrusted,
                Measure::Words,
                Some(Input::Int(count)),
            );
            fresh.place(390., 800.);
            assert_eq!(
                frames,
                fresh.frames(),
                "only_sizes {only_sizes}, count {count}"
            );
        }
        assert!(layout.measured() > 60);
    }
}

#[test]
fn recalled_fill_width_reuses_only_unbroken_text() {
    let bytes = compile(
        r#"state value = "short"
VStack { Text(value).frame(maxWidth: .infinity).id("label") }"#,
    );
    let mut layout = Layout::open(&bytes, Trust::App, Measure::Words, None);
    for width in [160., 80., 160., 80., 160.] {
        layout.place(width, 200.);
    }
    assert_eq!(layout.host.calls, 3);
    layout.set(Input::Text("one two three four five six"));
    layout.place(80., 200.);
    let narrow = layout.named_frame("label");
    layout.place(160., 200.);
    assert!(layout.named_frame("label").height < narrow.height);
    let before = layout.host.calls;
    layout.place(80., 200.);
    assert_eq!(layout.host.calls, before + 1);
    assert_eq!(layout.named_frame("label"), narrow);
}

#[test]
fn widening_a_panel_restores_the_full_text_frame() {
    for (text, size) in [("3", 13), ("😀", 40), ("A", 24), ("2 3", 13), ("Settings", 13)] {
        for modifier in ["", ".lineLimit(1)", ".align(.center)"] {
            let bytes = compile(&format!(r#"
                state panel = 200
                VStack {{ VStack {{ Text("{text}").font(size: {size}){modifier}.id("title") }}.frame(width: panel) }}
            "#));
            let open = |width| {
                let mut layout = Layout::open(&bytes, Trust::Untrusted, Measure::Words, Some(Input::Double(width)));
                layout.place(300., 200.);
                layout
            };
            let expected = open(200.).named_frame("title");
            assert!(expected.width > 5.);
            for width in [0., 1., 5.] {
                let mut layout = open(width);
                layout.set(Input::Double(200.));
                layout.place(300., 200.);
                assert_eq!(layout.named_frame("title"), expected, "{text}{modifier} from {width}");
            }
        }
    }
}

#[test]
fn root_proposals_evict_the_least_recent_of_three_answers() {
    let mut layout = Layout::open(
        &compile(r#"VStack { Text("one two three four five six") }"#),
        Trust::Untrusted,
        Measure::CachedWords,
        None,
    );
    let probe = |layout: &mut Layout, width| {
        let size = Size { width, height: f64::INFINITY };
        layout.page.host_element(&mut layout.host, None, size, None, false).unwrap().0
    };
    let [a, b, c] = [60., 90., 120.].map(|w| probe(&mut layout, w));
    assert_ne!(a, c);
    let measured = layout.measured();
    assert_eq!(probe(&mut layout, 60.), a);
    assert_eq!(probe(&mut layout, 120.), c);
    assert_eq!(probe(&mut layout, 90.), b);
    assert_eq!(layout.measured(), measured);
    probe(&mut layout, 150.);
    let fourth = layout.measured();
    assert_eq!(probe(&mut layout, 90.), b);
    assert_eq!(probe(&mut layout, 120.), c);
    assert_eq!(layout.measured(), fourth);
    assert_eq!(probe(&mut layout, 60.), a);
    assert!(layout.measured() > fourth);
}

#[test]
fn nested_baselines_read_both_labels_equally_often() {
    for unit in [12, 26] {
        let source = format!(r#"
            HStack(spacing: 4, alignment: .firstBaseline) {{
                HStack(spacing: 2, alignment: .firstBaseline) {{
                    Text("USD").font(size: {unit}).id("unit")
                    Text("42").font(size: 24).id("price")
                }}.padding(top: 3).id("amount")
                Text("per seat").font(size: 14).id("period")
            }}
        "#);
        let mut layout = Layout::open(&compile(&source), Trust::Untrusted, Measure::Baseline(Default::default()), None);
        layout.place(320., 100.);
        let amount = layout.named_frame("amount").y;
        let baseline = layout.named_frame("period").y + 14.;
        assert_eq!(amount + layout.named_frame("unit").y + unit as f64, baseline);
        assert_eq!(amount + layout.named_frame("price").y + 24., baseline);
        let Measure::Baseline(metrics) = &layout.host.measure else { unreachable!() };
        let reads = |name| {
            let at = layout.page.named_instance(name).unwrap();
            metrics[&layout.page.session().instances()[at as usize].identity].1
        };
        assert!(reads("price") > 0);
        assert_eq!(reads("unit"), reads("price"));
    }
}

#[test]
fn measured_height_follows_text_after_placement() {
    let bytes = compile("state title = \"A\"\nVStack(spacing: 0) { Text(title).lineLimit(10) }.fillWidth()");
    let mut layout = Layout::open(&bytes, Trust::Untrusted, Measure::ExactWrap, None);
    let offer = Size { width: 70., height: f64::INFINITY };
    let short = Size { width: 70., height: 16. };
    assert_eq!(proposal(&mut layout, offer, None), short);
    layout.place(70., 16.);
    layout.set(Input::Text(&"a".repeat(25)));
    assert_eq!(proposal(&mut layout, offer, None), Size { width: 70., height: 48. });
    layout.set(Input::Text("B"));
    assert_eq!(proposal(&mut layout, offer, None), short);
}

#[test]
fn placing_text_expands_negative_margins_and_clamps_oversized_ones() {
    let origin = loom_runtime::controls::Point { x: 3., y: 4. };
    let size = Size { width: 12., height: 8. };
    for (margin, expected) in [
        ("leading: -5", Frame { x: -2., y: 4., width: 17., height: 8. }),
        ("top: -6", Frame { x: 3., y: -2., width: 12., height: 14. }),
        ("top: 9, leading: 13", Frame { x: 16., y: 13., width: 0., height: 0. }),
    ] {
        let bytes = compile(&format!(r#"Text("margin").margin({margin})"#));
        let mut layout = Layout::open(&bytes, Trust::Untrusted, Measure::Fractional, None);
        let result = layout.page.host_element(&mut layout.host, None, size, Some(origin), true).unwrap();
        assert_eq!(result.1, expected, "{margin}");
    }
}
