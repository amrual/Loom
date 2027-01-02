#![forbid(unsafe_code)]

use loom_compiler::{Options, libraries::Libraries};
use loom_runtime::access::AccessHost;
use loom_runtime::display::{Grid, HostWallpaper};
use loom_runtime::layout::box_model::Size;
use loom_runtime::layout::engine::TextAnswer;
use loom_runtime::layout::page::{TextHost, TextItem};
use loom_runtime::layout::tree::Kind;
use loom_runtime::letters::characters;
use loom_runtime::model::{Frame, Trust};
use loom_runtime::page::{HostPlacement, Page, Surface};

enum Metrics {
    Fixed,
    Card,
    Shrink,
}

impl AccessHost for Metrics {}

impl TextHost for Metrics {
    fn text(&mut self, item: TextItem<'_>, limit: f64) -> TextAnswer {
        let (width, height) = match self {
            Self::Fixed => {
                let w = (characters(item.text).count() * 7) as f64;
                if limit > 0. && w > limit {
                    (limit, 16. * (w / limit).ceil())
                } else {
                    (w, 16.)
                }
            }
            Self::Card => (30., 16.),
            Self::Shrink => {
                let w = item.text.len() as f64 * 7.3;
                if w <= limit {
                    (w, 17.)
                } else {
                    (limit, 17. * (w / limit.max(1.)).ceil())
                }
            }
        };
        TextAnswer {
            size: Size { width, height },
            reusable: true,
        }
    }

    fn image(&mut self, _: &str) -> Size {
        Size {
            width: 20.,
            height: 20.,
        }
    }
}

struct Placement {
    measured: Option<Size>,
    nodes: Vec<(Kind, Frame)>,
}

impl Placement {
    fn visible(&self) -> Vec<[f64; 4]> {
        self.nodes
            .iter()
            .filter(|(kind, _)| !kind.transparent())
            .map(|(_, f)| [f.x, f.y, f.width, f.height])
            .collect()
    }
}

fn place(source: &str, [width, height]: [f64; 2], mut host: Metrics) -> Placement {
    let bytes = loom_compiler::compile(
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
    .unwrap();
    let mut page = Page::prepare_hosted(
        &bytes,
        Trust::Untrusted,
        &[],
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
    let surface = Surface {
        viewport: Size { width, height },
        grid: Grid {
            factor: 1.,
            backing: 2.,
        },
        ..Surface::default()
    };
    let measured = matches!(host, Metrics::Card).then(|| {
        let limit = Size {
            width,
            height: f64::INFINITY,
        };
        page.measure_proposal(&mut host, limit, &surface, Some(&mut Vec::new()))
            .unwrap()
    });
    let options = HostPlacement {
        heights: Vec::new(),
        curve: None,
        holds_hidden_pages: false,
        resize: false,
        reflow: false,
        fractional: false,
        margin: 250.,
        least_pass_limit: 16_384,
        measures_per_view: 64,
    };
    page.place_host_frames(
        &mut host,
        surface,
        options,
        &[],
        Vec::new(),
        (false, 0, None),
    )
    .unwrap();
    let snapshot = page.snapshot().unwrap();
    let layout = snapshot.layout;
    let nodes = (0..snapshot.session.instances().len())
        .map(|i| {
            let node = layout.layout.tree.n(layout.element(i).unwrap());
            (node.kind, node.frame)
        })
        .collect();
    Placement { measured, nodes }
}

#[test]
fn filling_with_an_alignment_still_fills() {
    let size = |modifier: &str| {
        let source =
            format!("ZStack {{ HStack {{ Rect().frame(width: 40, height: 20) }}{modifier} }}");
        let (_, row) = place(&source, [300., 100.], Metrics::Fixed).nodes[1];
        [row.width, row.height]
    };
    assert_eq!(size(".fillWidth()"), [300., 20.]);
    assert_eq!(size(".fillWidth(alignment: .leading)"), [300., 20.]);
    assert_eq!(size(".fillHeight(alignment: .top)"), [40., 100.]);
}

fn spacers(source: &str, height: f64) -> Vec<f64> {
    place(source, [300., height], Metrics::Fixed)
        .nodes
        .into_iter()
        .skip(1)
        .filter(|(kind, _)| *kind == Kind::Spacer)
        .map(|(_, f)| f.height)
        .collect()
}

#[test]
fn fixed_spacers_keep_their_height_in_a_screen() {
    let source = r#"ScrollView { VStack(spacing: 0) { Spacer().frame(height: 20); Text("a"); Spacer().frame(height: 10); Text("b"); Spacer().frame(height: 40) } }"#;
    assert_eq!(spacers(source, 600.), [20., 10., 40.]);
    assert_eq!(spacers(source, 50.), [20., 10., 40.]);
}

#[test]
fn fixed_spacer_stays_fixed_next_to_a_flexible_one() {
    let source = r#"VStack(spacing: 0) { Spacer().frame(height: 10); Text("a"); Spacer() }"#;
    assert_eq!(spacers(source, 200.), [10., 174.]);
}

#[test]
fn horizontal_fixed_spacer() {
    let source =
        r#"HStack(spacing: 0) { Text("ab"); Spacer().frame(width: 12); Text("cd"); Spacer() }"#;
    let placed = place(source, [200., 40.], Metrics::Fixed);
    let children = &placed.nodes[1..];
    assert_eq!(children[1].1.width, 12.);
    assert_eq!(children[2].1.x, 26.);
}

fn card(body: &str, window: [f64; 2]) -> (Size, Vec<[f64; 4]>) {
    let source = format!("state n = 0\ncomponent Card() {{\n{body}\n}}\nCard()");
    let placement = place(&source, window, Metrics::Card);
    (placement.measured.unwrap(), placement.visible())
}

#[test]
fn a_let_above_the_root_view_keeps_its_place() {
    let column = |side: &str| {
        format!("Rect().frame(width: 50, height: {side}).background(\"#ff0000\")\nSpacer()")
    };
    let stack =
        |content: &str| format!("VStack(spacing: 0, alignment: .leading) {{\n{content}\n}}");
    let window = [300., 400.];
    let plain = card(&stack(&column("20 + n")), window);
    assert_eq!(
        plain.1,
        [
            [0., 0., 300., 400.],
            [0., 0., 50., 20.],
            [0., 20., 0., 380.]
        ]
    );
    let inner = column("a");
    assert_eq!(
        card(&format!("let a = 20 + n\n{}", stack(&inner)), window),
        plain
    );
    assert_eq!(
        card(&stack(&format!("let a = 20 + n\n{inner}")), window),
        plain
    );
}

#[test]
fn every_root_is_laid_out_as_without_the_let() {
    let roots = [
        "HStack(spacing: 4) { Rect().frame(width: 50, height: 20)\nText(\"a\") }",
        "ZStack(alignment: .topLeading) { Rect().frame(width: 50, height: 20) }.frame(width: 80, height: 60).padding(6)",
        "ZStack { Rect().frame(width: 50, height: 20) }.frame(maxWidth: .infinity)",
        "ScrollView { Rect().frame(width: 50, height: 900) }",
        "Text(\"a\").padding(4)",
        "Rect().frame(width: 50, height: 20)",
        "if n == 0 { Rect().frame(width: 50, height: 20) } else { Text(\"a\") }",
    ];
    for root in roots {
        for window in [[300., 400.], [40., 30.]] {
            let plain = card(root, window);
            assert_eq!(
                card(&format!("let a = n + 1\n{root}"), window),
                plain,
                "{root}"
            );
            assert_eq!(
                card(&format!("let a = n + 1\nlet b = a + n\n{root}"), window),
                plain,
                "{root}"
            );
        }
    }
}

#[test]
fn several_views_below_the_let_stay_centered() {
    let body =
        "let a = 20 + n\nRect().frame(width: 50, height: a)\nRect().frame(width: 10, height: 10)";
    assert_eq!(
        card(body, [300., 400.]).1,
        [[125., 190., 50., 20.], [145., 195., 10., 10.]]
    );
}

#[test]
fn stack_frames_stay_the_same() {
    let source = r#"VStack(spacing: 3) {
    HStack(spacing: 5) {
        Text("a long title that will need to shrink a lot").priority(1)
        Text("subtitle that also shrinks")
        Text("third")
        Image("x")
        Spacer()
    }
    HStack(spacing: 4) {
        Text("left")
        Spacer()
        Text("right side").grow(2)
        Rect().fill(.accent).grow()
    }
    HStack {
        Text("one one one one one one one one")
        Text("two two two two two two")
        Text("three three three").priority(2)
        Text("four")
    }
    VStack(spacing: 2) {
        Text("top")
        Spacer()
        Spacer().frame(height: 7)
        Rect().fill(.accent).grow(3)
        Text("bottom").frame(maxWidth: .infinity)
    }.frame(height: 160)
    HStack(alignment: .firstBaseline) {
        Text("base")
        VStack { Text("a") Text("b") }
    }
    ZStack { Text("z").padding(4) Rect().fill(.accent).frame(width: 30, height: 9) }
}"#;
    let expected: [[f64; 4]; 31] = [
        [0.0, 0.0, 233.0, 517.0],
        [0.0, 0.0, 233.0, 3230.0],
        [0.0, 1598.0, 193.0, 34.0],
        [198.0, 0.0, 0.0, 3230.0],
        [203.0, 1300.0, 0.0, 629.0],
        [208.0, 1605.0, 20.0, 20.0],
        [233.0, 1615.0, 0.0, 0.0],
        [0.0, 3233.0, 232.2, 17.0],
        [0.0, 0.0, 29.2, 17.0],
        [33.2, 8.0, 47.0, 0.0],
        [84.2, 0.0, 96.0, 17.0],
        [184.2, 0.0, 48.0, 17.0],
        [0.0, 3253.0, 232.1, 153.0],
        [0.0, 0.0, 28.0, 153.0],
        [36.0, 25.0, 28.0, 102.0],
        [72.0, 68.0, 124.1, 17.0],
        [204.1, 59.0, 28.0, 34.0],
        [0.0, 3409.0, 233.0, 160.0],
        [105.0, 0.0, 21.9, 17.0],
        [116.0, 19.0, 0.0, 27.0],
        [116.0, 48.0, 0.0, 7.0],
        [0.0, 57.0, 233.0, 84.0],
        [0.0, 143.0, 233.0, 17.0],
        [94.0, 3572.0, 44.5, 42.0],
        [0.0, 25.0, 29.2, 17.0],
        [37.2, 0.0, 7.3, 42.0],
        [0.0, 0.0, 7.3, 17.0],
        [0.0, 25.0, 7.3, 17.0],
        [101.0, 3617.0, 30.0, 25.0],
        [7.0, 0.0, 15.3, 25.0],
        [0.0, 8.0, 30.0, 9.0],
    ];
    let frames = place(source, [233., 517.], Metrics::Shrink).visible();
    assert_eq!(frames.len(), expected.len());
    for (index, (got, want)) in frames.into_iter().zip(expected).enumerate() {
        assert_eq!(
            got.map(f64::to_bits),
            want.map(f64::to_bits),
            "frame {index}: {got:?}, expected {want:?}"
        );
    }
}

struct SplitMix(u64);

impl SplitMix {
    fn int(&mut self, bound: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) % bound as u64) as usize
    }

    fn text(&mut self) -> String {
        format!("Text(\"{}\")", "a".repeat(1 + self.int(40)))
    }

    fn children(&mut self, depth: usize, limit: usize) -> String {
        (0..1 + self.int(limit))
            .map(|_| self.child(depth + 1))
            .collect::<Vec<_>>()
            .join(" ")
    }

    fn shrinkable(&mut self, depth: usize) -> String {
        let priorities = [
            "",
            "",
            ".priority(1)",
            ".priority(2)",
            ".priority(-1)",
            ".priority(0.5)",
            ".priority(1)",
            ".priority(3)",
        ];
        let item = match self.int(7) {
            0 if depth < 2 => format!(
                "HStack(spacing: {}) {{ {} }}",
                self.int(9),
                self.children(depth, 4)
            ),
            1 if depth < 2 => format!("VStack(spacing: 2) {{ {} }}", self.children(depth, 3)),
            2 => format!("{}.frame(minWidth: {})", self.text(), self.int(80)),
            3 => format!("{}.frame(maxWidth: {})", self.text(), self.int(120)),
            4 => format!("{}.padding(h: {})", self.text(), self.int(12)),
            _ => self.text(),
        };
        item + priorities[self.int(priorities.len())]
    }

    fn child(&mut self, depth: usize) -> String {
        match self.int(14) {
            0 => "Image(\"x\")".into(),
            1 => format!(
                "Rect().fill(.accent).frame(width: {}, height: 8)",
                self.int(60)
            ),
            2 => "Spacer()".into(),
            3 => format!("Spacer().frame(width: {})", self.int(10)),
            4 => format!("{}.grow({})", self.text(), 1 + self.int(2)),
            5 => self.text() + ".frame(maxWidth: .infinity)",
            _ => self.shrinkable(depth),
        }
    }

    fn stacks(mut self) -> (String, f64) {
        let mut rows = Vec::new();
        for _ in 0..4 + self.int(8) {
            let count = match self.int(10) {
                0 => 40 + self.int(160),
                1 => 12 + self.int(20),
                _ => 1 + self.int(8),
            };
            let children = (0..count)
                .map(|_| {
                    if self.int(5) == 0 {
                        self.child(0)
                    } else {
                        self.shrinkable(0)
                    }
                })
                .collect::<Vec<_>>();
            rows.push(format!(
                "HStack(spacing: {}) {{ {} }}",
                self.int(9),
                children.join(" ")
            ));
        }
        let width = self.int(700) as f64 + self.int(10) as f64 / 10.;
        (
            format!("VStack(spacing: 1) {{ {} }}", rows.join(" ")),
            width,
        )
    }
}

fn wide_stack() -> String {
    let children = (0..3000)
        .map(|i| {
            let text = "a".repeat(1 + i % 13);
            let priority = if i % 3 == 0 {
                format!(".priority({})", i % 5)
            } else {
                String::new()
            };
            format!("Text(\"{text}\"){priority}")
        })
        .collect::<Vec<_>>();
    format!("HStack(spacing: 1) {{ {} }}", children.join(" "))
}

fn digest(source: &str, width: f64) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for (_, frame) in place(source, [width, 100_000.], Metrics::Shrink).nodes {
        for value in [frame.x, frame.y, frame.width, frame.height] {
            for byte in value.to_le_bytes() {
                hash = (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3);
            }
        }
    }
    hash
}

#[test]
fn randomized_stacks_match_the_quadratic_shrink_pass() {
    let mut hash = 0u64;
    for seed in 0..100 {
        let (source, width) = SplitMix(seed).stacks();
        hash = hash.wrapping_mul(31) ^ digest(&source, width);
    }
    hash = hash.wrapping_mul(31) ^ digest(&wide_stack(), 900.);
    assert_eq!(hash, 0x5788_c1c5_2d67_e65a);
}

#[test]
fn a_flexible_spacer_keeps_text_at_both_edges() {
    let source = r#"HStack { Text("ab"); Spacer(); Text("cd") }"#;
    let frames = place(source, [200., 40.], Metrics::Fixed).visible();
    assert_eq!(frames[1][0], 0.);
    assert_eq!(frames[3][0] + frames[3][2], 200.);
}

#[test]
fn higher_priority_text_keeps_its_measured_width() {
    let source = r#"HStack(spacing: 0) { Text("aaaaaaaaaaaaaaaaaaaa"); Text("bbbbbbbbbbbbbbbbbbbb").priority(1) }"#;
    let frames = place(source, [200., 100.], Metrics::Fixed).visible();
    assert_eq!(frames[1][2], 60.);
    assert_eq!(frames[2][2], 140.);
}
