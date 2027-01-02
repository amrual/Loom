use super::super::{
    DesktopMeasurer, Error,
    desktop_rows::{Laid, shape},
    resources::Paragraphs,
};
use loom_render::{
    text::TextLink,
    list::{TextLine, Trust},
    page_images::ImageAsset,
    page_text::PageText,
    runtime::{Page, PageSurface, Size},
};

fn encoded(source: &str) -> Vec<u8> {
    crate::desktop::text::tests::install_bundled();
    let options = loom_compiler::Options {
        trust: loom_compiler::Trust::App, prelude: None, libraries: &loom_compiler::libraries::Libraries::standard(),
        resolver: None, source_id: None, lints: false, pixels: false,
    };
    loom_compiler::compile(source, &options).unwrap().document.encoded().unwrap()
}

fn sized(width: f64, height: f64, right_to_left: bool) -> PageSurface {
    PageSurface { viewport: Size { width, height }, right_to_left, ..Default::default() }
}

struct Screen {
    page: Page<'static>,
    host: DesktopMeasurer,
    surface: PageSurface,
}

impl Screen {
    fn open(source: &str, surface: PageSurface) -> Self {
        let mut host = DesktopMeasurer::new(1.);
        let mut page = Page::open_owned(&encoded(source), Trust::App, &[], &[], surface, &mut host).unwrap();
        page.step(&[], &[], surface, &mut host).unwrap();
        Self { page, host, surface }
    }

    fn turn(&mut self, right_to_left: bool) {
        self.surface.right_to_left = right_to_left;
        self.page.step(&[], &[], self.surface, &mut self.host).unwrap();
    }

    fn read<T>(&mut self, read: impl FnOnce(&Laid<'_>, &loom_render::page_text::TextRequest<'_>) -> Result<T, Error>) -> T {
        let snapshot = self.page.snapshot().unwrap();
        let at = snapshot.session.instances().iter().position(|item| item.kind == loom_render::Kind::Text as u8).unwrap() as u32;
        let spot = snapshot.layout.text_spot(snapshot.session, at, Default::default()).unwrap().unwrap();
        self.host.at_spot(spot, snapshot.session, read).unwrap()
    }

    fn lines(&mut self) -> Vec<(f64, f64, std::ops::Range<usize>)> {
        self.read(|laid, request| {
            let letters = laid.page_letters(request)?;
            Ok(letters.lines.into_iter().map(|line| (line.left - request.inner.x, line.left - request.inner.x + line.width, line.bytes)).collect())
        })
    }

    fn size(&self) -> [f64; 2] {
        let snapshot = self.page.snapshot().unwrap();
        let at = snapshot.session.instances().iter().position(|item| item.kind == loom_render::Kind::Text as u8).unwrap();
        let frame = snapshot.layout.shifted_frame(snapshot.layout.element(at).unwrap());
        [frame.width, frame.height]
    }

    fn baselines(&mut self) -> Vec<f64> {
        let snapshot = self.page.snapshot().unwrap();
        let mut cache = Paragraphs::default();
        let mut found = Vec::new();
        PageText::default()
            .prepare_layers(&snapshot, |_, field, request, output| {
                let mut theme = snapshot.layout.theme.clone();
                let (block, _) = shape(&mut cache, &mut Vec::new(), &request, output, &mut theme, field, None, 1., &mut Vec::new(), |_| Ok(()), |_, _| Ok(()))?;
                let body = output.written_lines().iter().find(|line: &&TextLine| line.block == block.handle());
                found.push(f64::from(body.unwrap().baseline));
                Ok(())
            })
            .unwrap();
        found
    }
}

fn worded(modifiers: &str, text: &str) -> String {
    format!(r#"VStack(alignment: .leading) {{ Text("{text}"){modifiers}.firstLineIndent(39).frame(width: 220).font(size: 13).id("text") }}.onLink {{ emit("open", url) }}"#)
}

fn nine(modifiers: &str, right_to_left: bool) -> Vec<(f64, f64, std::ops::Range<usize>)> {
    Screen::open(&worded(modifiers, "one two three four five six seven eight nine"), sized(220., 120., right_to_left)).lines()
}

fn near(found: f64, wanted: f64, within: f64, what: &str) {
    assert!((found - wanted).abs() <= within, "{what}: {found} != {wanted}");
}

#[test]
fn the_indent_is_on_the_side_where_a_paragraph_starts() {
    let (left, right) = (nine("", false), nine("", true));
    assert_eq!(right.len(), 2);
    near(right[0].1, 220. - 39., 1., "first");
    near(right[1].1, 220., 1., "second");
    let bytes = |lines: &[(f64, f64, std::ops::Range<usize>)]| lines.iter().map(|line| line.2.clone()).collect::<Vec<_>>();
    assert_eq!(bytes(&right), bytes(&left));
    near(nine(".lineLimit(1)", true)[0].1, 220. - 39., 1., "limited");
    let short = Screen::open(&worded("", "one"), sized(220., 120., true)).lines();
    near(short[0].1, 220. - 39., 1., "short");
}

#[test]
fn every_alignment_is_the_mirror_of_the_other_direction() {
    for align in ["leading", "center", "trailing"] {
        let modifier = format!(".textAlign(.{align})");
        let (left, right) = (nine(&modifier, false), nine(&modifier, true));
        assert_eq!(left.len(), right.len());
        for (a, b) in left.iter().zip(&right) {
            assert_eq!(a.2, b.2);
            near(b.1, 220. - a.0, 1., align);
            near(b.0, 220. - a.1, 1., align);
        }
    }
}

#[test]
fn left_to_right_text_keeps_its_indent_on_the_left() {
    for (modifier, right_to_left) in [("", false), (".layoutDirection(.leftToRight)", true), (".textAlign(.natural)", true)] {
        let lefts: Vec<f64> = nine(modifier, right_to_left).iter().map(|line| line.0).collect();
        assert_eq!(lefts, [39., 0.], "{modifier}");
    }
    for line in nine(".textAlign(.trailing)", false) {
        near(line.1, 220., 1., "trailing");
    }
}

#[test]
fn an_indented_text_keeps_its_lines_at_its_own_width_in_both_directions() {
    let source = r#"VStack(alignment: .leading) { Text("one two three four, https://example.com/a-long-link five six seven").firstLineIndent(39).font(size: 13).id("text") }.onLink { emit("open", url) }"#;
    let measured = |width: f64, right_to_left| {
        let mut screen = Screen::open(source, sized(width, 120., right_to_left));
        let lines: Vec<_> = screen.lines().into_iter().map(|line| line.2).collect();
        (screen.size(), lines)
    };
    for width in (60..=420).step_by(3).map(f64::from) {
        let (known, turned) = (measured(width, false), measured(width, true));
        assert_eq!(turned.0, known.0, "{width}");
        assert_eq!(turned.1, known.1, "{width}");
        assert_eq!(measured(turned.0[0], true).1, turned.1, "{width}");
    }
}

#[test]
fn a_turned_interface_moves_the_indent_of_a_known_text() {
    let mut screen = Screen::open(r#"VStack { Text("one").firstLineIndent(39).frame(width: 220) }"#, sized(220., 120., false));
    let left = screen.lines()[0].1;
    screen.turn(true);
    near(screen.lines()[0].1, 220. - 39., 1., "turned");
    screen.turn(false);
    near(screen.lines()[0].1, left, 0.01, "back");
}

#[test]
fn first_baseline_uses_the_first_line_inside_the_quote() {
    let mut screen = Screen::open(r#"HStack(alignment: .firstBaseline) {
        Text("A").font(size: 34).id("letter")
        Text(spans: [["text": "quoted", "quote": ["id": "q", "space": 4, "header": "Swift", "code": true]]]).id("quote")
    }"#, sized(220., 120., false));
    let baselines = screen.baselines();
    assert_eq!(baselines.len(), 2);
    near(baselines[0], baselines[1], 0.5, "baseline");
}

#[derive(Default)]
struct Parts {
    pictures: Vec<[f64; 3]>,
    backgrounds: Vec<[f64; 3]>,
    links: Vec<[f64; 3]>,
    marks: Vec<[f64; 3]>,
    selection: Vec<[f64; 3]>,
    letters: Vec<[f64; 3]>,
}

fn parts(modifiers: &str) -> Parts {
    let rich = r##"[["image": "photo", "text": "*"], ["text": " "], ["text": "link", "link": "open"], ["text": " "], ["text": "secret", "spoiler": true], ["text": " "],
    ["text": "mark", "background": "#ffee00"], ["text": "\nsecond "], ["text": "line", "link": "below"]]"##;
    let source = format!(r#"VStack(alignment: .leading) {{ Text(spans: {rich}).selectable(){modifiers}.frame(width: 220).font(size: 13).id("text") }}.onLink {{ emit("open", url) }}"#);
    let mut screen = Screen::open(&source, sized(220., 120., true));
    let mut parts = Parts::default();
    let snapshot = screen.page.snapshot().unwrap();
    let mut cache = Paragraphs::default();
    PageText::default()
        .prepare_layers(&snapshot, |_, field, request, output| {
            let mut theme = snapshot.layout.theme.clone();
            let resolve = |batch: &mut loom_render::page_images::PageImages| {
                batch.answer_inline(|_| Ok(Some(ImageAsset { handle: 1, size: Size { width: 16., height: 16. }, tint: None, time: 0., grows: 1., viewport: None }))).map(|_| ())
            };
            shape(&mut cache, &mut Vec::new(), &request, output, &mut theme, field, None, 1., &mut Vec::new(), resolve, |_, _| Ok(()))?;
            parts.backgrounds = output.written_backgrounds().iter().map(|part| [f64::from(part.frame.x), f64::from(part.frame.width), f64::from(part.frame.y) - request.inner.y]).collect();
            Ok(())
        })
        .unwrap();
    screen.read(|laid, request| {
        let rects = |ranges: &[(usize, usize)]| {
            let links: Vec<_> = ranges.iter().map(|&(start, end)| TextLink { range: start..end, text: String::new(), target: String::new(), is_answered: false }).collect();
            Ok::<_, Error>(laid.link_frames(request, &links)?.into_iter().flatten().map(|frame| [frame.x, frame.width, frame.y - request.inner.y]).collect::<Vec<_>>())
        };
        let lines = laid.page_letters(request)?.lines;
        parts.pictures = rects(&[(0, 1)])?;
        parts.marks = rects(&[(0, 1), (2, 6), (7, 13), (26, 30)])?;
        parts.links = rects(&[(2, 6), (26, 30)])?;
        parts.selection = rects(&lines.iter().map(|line| (line.bytes.start, line.bytes.end)).collect::<Vec<_>>())?;
        parts.letters = lines.iter().flat_map(|line| line.letters.iter().map(|letter| [line.left + letter.left, letter.right - letter.left, line.y - request.inner.y])).collect();
        Ok(())
    });
    parts
}

#[test]
fn pictures_links_spoilers_highlights_selection_and_marks_move_with_the_first_line() {
    let (plain, indented) = (parts(""), parts(".firstLineIndent(39)"));
    let second = plain.letters.last().unwrap()[2] - 4.;
    let check = |actual: &[[f64; 3]], before: &[[f64; 3]], name: &str| {
        assert_eq!(actual.len(), before.len(), "{name}");
        for (a, b) in actual.iter().zip(before) {
            let moved = if b[2] < second { b[0] - 39. } else { b[0] };
            near(a[0], moved, 0.01, name);
            near(a[1], b[1], 0.01, name);
            near(a[2], b[2], 0.01, name);
        }
    };
    assert_eq!([plain.pictures.len(), plain.backgrounds.len(), plain.links.len(), plain.selection.len()], [1, 1, 2, 2]);
    check(&indented.pictures, &plain.pictures, "picture");
    check(&indented.backgrounds, &plain.backgrounds, "highlight");
    check(&indented.links, &plain.links, "links");
    check(&indented.marks, &plain.marks, "marks");
    check(&indented.selection, &plain.selection, "selection");
    check(&indented.letters, &plain.letters, "letters");
}

#[path = "desktop_found_text_tests.rs"]
mod found_text_tests;

#[path = "desktop_look_rules_tests.rs"]
mod look_rules_tests;
