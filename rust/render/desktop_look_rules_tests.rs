use super::*;
use loom_render::{page_text::{QuoteBox, TextBackground}, text::TextLink};

type Rect = [f64; 4];

impl Screen {
    fn painted(&mut self) -> (Vec<TextBackground>, Vec<QuoteBox>) {
        let snapshot = self.page.snapshot().unwrap();
        let mut cache = Paragraphs::default();
        let mut painted = (Vec::new(), Vec::new());
        PageText::default()
            .prepare_layers(&snapshot, |_, field, request, output| {
                let mut theme = snapshot.layout.theme.clone();
                shape(&mut cache, &mut Vec::new(), &request, output, &mut theme, field, None, 1., &mut Vec::new(), |_| Ok(()), |_, _| Ok(()))?;
                painted = (output.written_backgrounds().to_vec(), output.written_quotes().to_vec());
                let [x, y] = [request.inner.x, request.inner.y];
                painted.0.iter_mut().for_each(|background| (background.frame.x, background.frame.y) = (background.frame.x - x, background.frame.y - y));
                painted.1.iter_mut().for_each(|quote| (quote.frame.x, quote.frame.y) = (quote.frame.x - x, quote.frame.y - y));
                Ok(())
            })
            .unwrap();
        painted
    }

    fn words(&mut self, ranges: &[std::ops::Range<usize>]) -> Vec<Rect> {
        self.read(|laid, request| {
            let links: Vec<_> = ranges.iter().map(|range| TextLink { range: range.clone(), text: String::new(), target: String::new(), is_answered: false }).collect();
            Ok(laid.link_frames(request, &links)?.into_iter().flatten().map(|frame| [frame.x, frame.y, frame.width, frame.height]).collect())
        })
    }

    fn text_frames(&self) -> Vec<Rect> {
        let snapshot = self.page.snapshot().unwrap();
        let texts = snapshot.session.instances().iter().enumerate().filter(|(_, item)| item.kind == loom_render::Kind::Text as u8);
        texts
            .map(|(at, _)| {
                let frame = snapshot.layout.shifted_frame(snapshot.layout.element(at).unwrap());
                [frame.x, frame.y, frame.width, frame.height]
            })
            .collect()
    }
}

fn styled(body: &str) -> Screen {
    Screen::open(&format!("ZStack(alignment: .topLeading) {{ {body} }}.font(size: 14).padding(20)"), sized(320., 160., false))
}

fn rect(background: &TextBackground) -> Rect {
    [background.frame.x, background.frame.y, background.frame.width, background.frame.height].map(f64::from)
}

#[test]
fn padding_moves_the_text_with_its_links() {
    let measured = |background: &str| {
        let mut screen = styled(&format!(r#"Text {{ Span("one "); Span("two"){background}.link("a"); Span(" three") }}"#));
        let line = screen.lines()[0].clone();
        (line.1 - line.0, screen.size()[0], screen.words(&[4..7])[0])
    };
    let (line, width, link) = measured("");
    for (background, padding) in [(".background(.red)", 4.), (".background(.red, padding: 10)", 10.), (".background(.red, padding: 0)", 0.), (".badge(.red)", 0.), (".pill(.red)", 0.)] {
        let (padded, wide, moved) = measured(background);
        near(padded, line + padding * 2., 0.01, background);
        near(wide, width + padding * 2., 1., background);
        near(moved[0], link[0] + padding, 0.01, background);
        near(moved[0] + moved[2], link[0] + link[2] + padding * 2., 0.01, background);
    }
}

#[test]
fn a_wrapped_background_has_one_box_on_each_line() {
    let mut screen = styled(r#"Text { Span("See "); Span("this background runs over several lines").background(.red); Span(", then text") }.frame(width: 110)"#);
    let (backgrounds, _) = screen.painted();
    assert!(backgrounds.len() > 2);
    assert!(backgrounds.iter().all(|background| background.block.is_none()));
    let (lines, metrics, baselines, first) = screen.read(|laid, request| {
        let lines = laid.page_letters(request)?.lines;
        let top = laid.page_letters(request)?.top;
        let baselines: Vec<f64> = (0..lines.len()).map(|line| top + laid.grid.baseline(line)).collect();
        let first = f64::from(crate::desktop::text::loom_text_x(laid.block.handle(), 0, 4));
        Ok((lines.iter().map(|line| line.width).collect::<Vec<_>>(), laid.line_metrics()?, baselines, first))
    });
    assert!(lines.iter().all(|&width| width <= 110.5), "{lines:?}");
    for (line, background) in backgrounds.iter().enumerate() {
        let [left, top, _, height] = rect(background);
        let (ascent, descent) = metrics[line];
        near(top + height / 2., baselines[line] - (ascent - descent) / 2., 0.01, "middle");
        near(left, if line == 0 { first - 4. } else { 0. }, 0.01, "left");
    }
}

#[test]
fn neighbouring_block_lines_share_one_shape() {
    let lines = ["General\\n", "A much longer second line\\n", "A much longer second one"].map(|text| format!(r#"["text": "{text}", "background": "red", "block": true]"#));
    let (backgrounds, _) = styled(&format!("Text(spans: [{}])", lines.join(", "))).painted();
    let mut groups = Vec::new();
    let mut rects = Vec::new();
    for background in &backgrounds {
        match background.block {
            Some(loom_render::page_text::BlockPart::Rect { group, .. }) => {
                groups.push(group);
                rects.push(rect(background));
            }
            Some(part) => groups.push(part.group()),
            None => panic!("a loose box"),
        }
    }
    assert!(groups.iter().all(|&group| group == groups[0]), "{groups:?}");
    assert_eq!(rects.len(), 3);
    for pair in rects.windows(2) {
        assert!(pair[0][1] + pair[0][3] >= pair[1][1], "{rects:?}");
    }
    assert!(rects[0][2] < rects[1][2]);
    assert_eq!(rects[1][2], rects[2][2]);
}

#[test]
fn a_background_covers_its_words_in_a_right_to_left_line() {
    for [before, marked, after] in [["שלום ", "עולם טוב", " לכולם"], ["אבג ", "12", " דהו"]] {
        let width = |text: &str| {
            let line = styled(&format!(r#"Text("{text}")"#)).lines()[0].clone();
            line.1 - line.0
        };
        let (words, last) = (width(marked), width(after));
        let (backgrounds, _) = styled(&format!(r#"Text {{ Span("{before}"); Span("{marked}").background(.red); Span("{after}") }}"#)).painted();
        assert_eq!(backgrounds.len(), 1, "{marked}");
        assert!(backgrounds[0].block.is_none(), "{marked}");
        let [left, _, made, _] = rect(&backgrounds[0]);
        near(left, last, 0.5, marked);
        near(made, words + 8., 0.5, marked);
    }
}

#[test]
fn a_background_inside_a_quote_stays_under_its_letters() {
    let span = |text: &str, background: &str| format!(r#"["text": "{text}", "quote": ["id": "q", "header": "Swift"]{background}]"#);
    for (shape, before, after) in [("", 4., 0.), (r#", "badge": true"#, 0., 3.)] {
        let background = format!(r#", "background": "red"{shape}"#);
        for align in ["start", "center", "end"] {
            let spans = [r#"["text": "before\n"]"#.to_owned(), span("one ", ""), span("two", &background), span("\\n", ""), span("three", &background)].join(", ");
            let mut screen = styled(&format!(r#"Text(spans: [{spans}]).textAlign("{align}").fillWidth()"#));
            let name = format!("{align}{shape}");
            let (backgrounds, quotes) = screen.painted();
            let letters = screen.words(&[11..14, 15..20]);
            let quote = quotes[0].frame;
            assert_eq!(backgrounds.len(), 2, "{name}");
            assert_eq!(letters.len(), 2, "{name}");
            for (background, letters) in backgrounds.iter().zip(&letters) {
                let [left, top, width, height] = rect(background);
                near(left, letters[0] - before, 0.01, &name);
                near(left + width, letters[0] + letters[2] + after, 0.01, &name);
                near(top, letters[1] - 1., 0.01, &name);
                near(top + height, letters[1] + letters[3] + 1., 0.01, &name);
                let (quote_left, quote_top) = (f64::from(quote.x), f64::from(quote.y));
                assert!(
                    left >= quote_left && top >= quote_top && left + width <= quote_left + f64::from(quote.width) && top + height <= quote_top + f64::from(quote.height),
                    "{name} {background:?} {quote:?}"
                );
            }
            near(rect(backgrounds.last().unwrap())[0], f64::from(quote.x) + 8. - before, 0.01, &name);
        }
    }
}

#[cfg(not(target_os = "macos"))]
#[test]
fn system_text_has_the_documented_lines_and_first_baselines() {
    let heights = |source: &str| {
        let screen = Screen::open(&format!("VStack(alignment: .leading) {{ {source} }}"), sized(400., 900., false));
        screen.text_frames().iter().map(|frame| frame[3]).collect::<Vec<_>>()
    };
    let sizes: Vec<_> = (10..=26).map(|size| format!(r#"Text("Hg").font(size: {size})"#)).collect();
    assert_eq!(heights(&sizes.join("\n")), [12., 14., 15., 16., 17., 19., 21., 22., 23., 24., 25., 28., 29., 30., 31., 32., 34.]);
    assert_eq!(heights("Text(\"one\\ntwo\\nthree\").font(size: 15)\nText(\"bold\").font(size: 13, weight: \"bold\")"), [57., 16.]);
    let baselines = [9., 11., 12., 13., 14., 13., 15., 16., 17., 18., 19., 19., 20., 21., 22., 23., 25.];
    for (size, baseline) in (10..=26).zip(baselines) {
        let mut screen = Screen::open(&format!(r#"VStack {{ Text("Hg").font(size: {size}) }}"#), sized(400., 100., false));
        let top = screen.text_frames()[0][1];
        assert_eq!(screen.baselines()[0] - top, baseline, "{size}");
    }
}

#[test]
fn text_is_measured_with_the_features_of_its_font() {
    let width = |features: &str| Screen::open(&format!(r#"VStack {{ Text("1234567890").font(size: 20){features} }}"#), sized(320., 160., false)).lines()[0].clone();
    let plain = width("");
    let (raised, none) = (width(r#".fontFeatures(["sups"])"#), width(r#".fontFeatures(["none"])"#));
    assert!(raised.1 - raised.0 < plain.1 - plain.0 - 10., "{raised:?} {plain:?}");
    assert_eq!(none.1 - none.0, plain.1 - plain.0);
}

#[cfg(target_os = "linux")]
#[test]
fn medium_text_is_wider_than_regular_and_narrower_than_semibold() {
    for text in ["Settings and Privacy", "Настройки"] {
        let width = |weight: &str| {
            let line = Screen::open(&format!(r#"VStack {{ Text("{text}").font(size: 40, weight: .{weight}) }}"#), sized(900., 160., false)).lines()[0].clone();
            line.1 - line.0
        };
        assert!(width("medium") > width("regular") + 0.5, "{text}");
        assert!(width("medium") < width("semibold") - 0.5, "{text}");
    }
}
