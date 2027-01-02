use super::{LoomLaidLine, LoomLaidQuote, LoomLaidText, LoomLayAsk, LoomLayQuote, loom_text_lay};
use super::super::{content_tests, page_lines_tests};
use crate::desktop::text::{self, LoomTextInterval, LoomTextRow, loom_text_base, loom_text_span, tests::install_bundled};
use loom_render::{Kind, runtime::{Align, Size}};
use std::ffi::CString;

#[derive(Clone, Copy)]
struct Quote {
    space: f64,
    header: Option<&'static str>,
}

const QUOTE: Quote = Quote { space: 4., header: None };
const FAMILY: &std::ffi::CStr = c".SystemUIFont";

#[derive(Clone, Copy)]
struct Look {
    width: f64,
    limit: u32,
    cut: u8,
    line_height: f64,
}

const LOOK: Look = Look { width: 200., limit: 0, cut: 0, line_height: -1. };

struct Block {
    answer: LoomLaidText,
    lines: Vec<LoomLaidLine>,
    boxes: Vec<LoomLaidQuote>,
    widths: Vec<f64>,
    rows: Vec<LoomTextRow>,
    id: u32,
}

impl Drop for Block {
    fn drop(&mut self) {
        text::loom_text_free(self.id);
    }
}

fn push(spans: &[&str], weight: f32, ellipsis: u32) {
    text::begin_text(Some(FAMILY.into()), 13., weight, 0, 0xff, ellipsis);
    for span in spans {
        let span = CString::new(*span).unwrap();
        loom_text_span(span.as_c_str().into(), FAMILY.into(), 13., weight, 0, 0xff, 0., 0.);
    }
    loom_text_base(FAMILY.into(), 13., weight, 0, 0xff);
}

fn lay(spans: &[&str], weight: f32, look: Look, quotes: &[LoomLayQuote]) -> (LoomLaidText, Vec<LoomLaidLine>, Vec<LoomLaidQuote>) {
    push(spans, weight, u32::MAX);
    let ask = LoomLayAsk { width: look.width, limit: look.limit, cut: look.cut, line_height: look.line_height, ..Default::default() };
    let mut lines = vec![LoomLaidLine::default(); 256];
    let mut boxes = vec![LoomLaidQuote::default(); quotes.len()];
    let answer = loom_text_lay(ask, quotes.into(), lines.as_mut_slice().into(), boxes.as_mut_slice().into());
    lines.truncate(answer.lines as usize);
    boxes.truncate(answer.boxes as usize);
    (answer, lines, boxes)
}

fn block(spans: &[(&str, Option<Quote>)], look: Look) -> Block {
    install_bundled();
    let mut start = 0;
    let mut quotes = Vec::new();
    for (span, quote) in spans {
        let end = start + span.encode_utf16().count() as u32;
        if let Some(Quote { space, header }) = *quote {
            let title = header.map_or(0., |title| lay(&[title], 500., Look { width: f64::INFINITY, limit: 1, ..LOOK }, &[]).0.width);
            quotes.push(LoomLayQuote { start, end, space, title, header: header.is_some() });
        }
        start = end;
    }
    let texts: Vec<_> = spans.iter().map(|span| span.0).collect();
    let (answer, lines, boxes) = lay(&texts, 400., look, &quotes);
    push(&texts, 400., answer.ellipsis);
    let mut rows: Vec<_> = lines.iter().map(|line| line.row).collect();
    let id = text::end_rows(rows.as_mut_slice().into());
    let widths = rows.iter().map(|row| f64::from(row.width)).collect();
    Block { answer, lines, boxes, widths, rows, id }
}

impl Block {
    fn leads(&self) -> Vec<f64> {
        self.lines.iter().map(|line| line.x).collect()
    }

    fn rects(&self, from: u32, to: u32, leads: bool) -> Vec<[f64; 4]> {
        let first = self.rows.iter().take_while(|row| row.end < from).count();
        let mut rects = Vec::new();
        for (index, row) in self.rows.iter().enumerate().skip(first).take_while(|(_, row)| row.start < to) {
            let (a, b) = (from.max(row.start), to.min(row.end));
            if a >= b {
                continue;
            }
            let mut spans = vec![LoomTextInterval::default(); 1.max(row.intervals as usize)];
            let count = text::text_intervals(self.id, index as u32, a, b, self.answer.runs_right_to_left, spans.as_mut_slice().into());
            let line = &self.lines[index];
            let x = if leads { line.x } else { 0. };
            for span in &spans[..count] {
                rects.push([x + span.lower, line.baseline - self.answer.ascent, span.upper - span.lower, self.answer.ascent + self.answer.descent]);
            }
        }
        rects
    }
}

#[test]
fn one_box_holds_every_wrapped_line_of_a_quote() {
    let words = "ab ".repeat(60);
    let plain = block(&[(words.as_str(), None)], LOOK);
    let quoted = block(&[("before\n", None), (words.as_str(), Some(QUOTE)), ("\nafter", None)], LOOK);
    let rects = quoted.rects(7, 7 + words.len() as u32, true);
    let before = quoted.rects(0, 6, false);
    let [quote] = &quoted.boxes[..] else { panic!("{} boxes", quoted.boxes.len()) };
    assert!(plain.widths.iter().any(|&width| width > 172.));
    assert!(quote.x + quote.width <= 200.);
    assert!(quoted.widths.iter().all(|width| width + 28. <= quote.width), "{:?}", quoted.widths);
    assert_eq!(rects.len(), quoted.rows.len() - 2);
    for &[x, y, width, height] in &rects {
        assert!(x >= quote.x && y >= quote.y && x + width <= quote.x + quote.width && y + height <= quote.y + quote.height, "{x} {y} {width} {height}");
    }
    let [[x, y, width, height]] = before[..] else { panic!("{before:?}") };
    assert!(!(x < quote.x + quote.width && quote.x < x + width && y < quote.y + quote.height && quote.y < y + height));
}

#[test]
fn every_quote_keeps_its_own_box_and_its_lines_start_where_they_did() {
    let quote = Some(QUOTE);
    let spans = [("one", quote), ("\n", None), ("a longer line", quote), ("\n\nplain\n", None), ("three\n\n", quote)];
    let block = block(&spans, LOOK);
    assert_eq!(block.rows.len(), 6);
    assert_eq!(block.boxes.len(), 3);
    assert!(block.boxes.iter().all(|part| part.width == block.boxes[0].width));
    assert_eq!(block.leads(), [8., 8., 0., 0., 8., 8.]);
    assert_eq!(block.rows.iter().map(|row| row.start).collect::<Vec<_>>(), [0, 4, 18, 19, 25, 31]);
}

#[test]
fn the_last_allowed_line_of_a_quote_is_cut_without_a_box() {
    let spans = [("before\n", None), ("one\ntwo\nthree", Some(QUOTE)), ("\nafter", None)];
    let whole = block(&spans, LOOK);
    assert_eq!((whole.rows.len(), whole.boxes.len(), whole.answer.truncated), (5, 1, false));
    for (limit, count) in [(1, 0), (2, 0), (3, 1), (4, 1)] {
        let block = block(&spans, Look { limit, ..LOOK });
        assert_eq!((block.rows.len(), block.boxes.len(), block.answer.truncated), (limit as usize, count, true), "limit {limit}");
    }
    let last = block(&spans, Look { limit: 2, ..LOOK });
    assert!(last.widths[1] > whole.widths[1]);
    assert_eq!(last.lines[1].x, 8.);
    let source = r#"ZStack { Text(spans: [["text": "before\n"], ["text": "one\ntwo\nthree", "quote": ["id": "q"]], ["text": "\nafter"]]).font(size: 13).lineLimit(2).textAlign("end").fillWidth() }"#;
    content_tests::run_sized(source, false, Size { width: 200., height: 200. }, |stage| {
        let snapshot = stage.page.snapshot().unwrap();
        let at = snapshot.session.instances().iter().position(|item| item.kind == Kind::Text as u8).unwrap() as u32;
        let spot = snapshot.layout.text_spot(snapshot.session, at, Default::default()).unwrap().unwrap();
        let left = stage.host.at_spot(spot, snapshot.session, |laid, request| {
            assert_eq!(request.alignment, Align::End);
            let quotes = laid.quotes.as_ref().unwrap();
            Ok(quotes.bands(request.block_origin(quotes.size), request)[1].origin[0] - request.inner.x)
        });
        assert!((left.unwrap() - (200. - last.widths[1])).abs() < 0.001, "{left:?} {}", last.widths[1]);
    });
}

#[test]
fn a_cut_quote_line_keeps_the_room_of_the_others() {
    let words = "ab ".repeat(60);
    let rest = format!("\n{words}");
    for (mode, cut) in [("tail", 0), ("middle", 1), ("head", 2), ("clip", 4)] {
        for limit in 1..=3 {
            let block = block(&[(words.as_str(), Some(QUOTE))], Look { limit, cut, ..LOOK });
            let last = limit as usize - 1;
            assert_eq!((block.rows.len(), block.answer.truncated), (limit as usize, true), "{mode} {limit}");
            assert_eq!(block.lines[last].x, 8., "{mode} {limit}");
            assert!(block.widths[last] > 150. && block.widths[last] <= 172., "{mode} {limit} {}", block.widths[last]);
            assert!(block.answer.width <= 200., "{mode} {limit}");
        }
        let after = block(&[("one", Some(QUOTE)), (rest.as_str(), None)], Look { limit: 2, cut, ..LOOK });
        assert_eq!(after.lines[1].x, 0., "{mode}");
        assert!(after.widths[1] > 180. && after.widths[1] <= 200., "{mode} {}", after.widths[1]);
    }
}

#[test]
fn a_cut_quote_ends_like_a_text_without_its_inset() {
    let text = "a quote that is longer than the lines it may take, so its end stays hidden behind the ellipsis";
    for cut in [0, 1, 2] {
        for space in [4., 10.] {
            let end = |block: &Block| block.rows.last().filter(|row| row.cut).map(|row| (row.head, row.tail));
            let quoted = block(&[(text, Some(Quote { space, ..QUOTE }))], Look { limit: 2, cut, ..LOOK });
            let plain = block(&[(text, None)], Look { width: 180. - space * 2., limit: 2, cut, ..LOOK });
            assert!(end(&plain).is_some(), "{cut} {space}");
            assert_eq!(end(&quoted), end(&plain), "{cut} {space}");
            assert_eq!(quoted.widths, plain.widths, "{cut} {space}");
            assert_eq!(quoted.answer.ellipsis, plain.answer.ellipsis, "{cut} {space}");
        }
    }
}

#[test]
fn a_header_stays_inside_a_text_with_tall_lines() {
    let block = block(&[("site", Some(Quote { header: Some("Swift"), ..QUOTE }))], Look { line_height: 80., ..LOOK });
    let quote = &block.boxes[0];
    assert!(quote.y >= 0.);
    assert!(quote.y + 22. < block.answer.height);
    assert_eq!(quote.height, 108.);
}

fn words(source: &str, at: impl Fn(&page_lines_tests::Page, f64, f64) -> Vec<f64>, block: &Block) -> Vec<String> {
    let _guard = crate::desktop::media::tests::exclusive();
    let mut page = page_lines_tests::Page::open_sized(source, [200., 200.], false);
    page.paint();
    let heights = at(&page, block.answer.ascent, block.answer.descent);
    heights.iter().filter_map(|&y| Some(page.marked(0, [14., y], 0)?.1)).collect()
}

fn baselines(block: &Block) -> Vec<f64> {
    block.lines.iter().map(|line| line.baseline).collect()
}

#[test]
fn a_point_belongs_to_the_nearest_line() {
    let quoted = block(&[("before\n", None), ("one\ntwo", Some(QUOTE)), ("\nafter", None)], LOOK);
    let lines = baselines(&quoted);
    let gaps: Vec<_> = lines.windows(2).map(|pair| pair[1] - pair[0]).collect();
    assert!(gaps[0] > gaps[1] && gaps[2] > gaps[1], "{gaps:?}");
    let source = r#"ZStack { Text(spans: [["text": "before\n"], ["text": "one\ntwo", "quote": ["id": "q"]], ["text": "\nafter"]]).font(size: 13).fillWidth() }"#;
    let middles = words(source, |_, ascent, _| lines.iter().map(|line| line - ascent / 2.).collect(), &quoted);
    assert_eq!(middles, ["before", "one", "two", "after"]);
    assert_eq!(words(source, |_, _, _| vec![-10., quoted.answer.height + 10.], &quoted), ["before", "after"]);
    let plain = block(&[("one\ntwo\nthree", None)], LOOK);
    let source = r#"ZStack { Text(spans: [["text": "one\ntwo\nthree"]]).font(size: 13).fillWidth() }"#;
    let line = plain.answer.advance;
    assert_eq!(words(source, |_, _, _| vec![0., line, 2. * line], &plain), ["one", "two", "three"]);
    assert_eq!(words(source, |_, _, _| vec![line - 0.01, 2. * line - 0.01, 3. * line - 0.01], &plain), ["one", "two", "three"]);
}

#[test]
fn a_tall_line_is_hit_where_its_letters_are() {
    let tall = block(&[("one\ntwo\n", None), ("three\nfour", Some(QUOTE))], Look { line_height: 80., ..LOOK });
    let source = r#"ZStack { Text(spans: [["text": "one\ntwo\n"], ["text": "three\nfour", "quote": ["id": "q"]]]).font(size: 13).lineHeight(points: 80).fillWidth() }"#;
    let lines = baselines(&tall);
    let top = words(source, |_, ascent, _| lines.iter().map(|line| line - ascent).collect(), &tall);
    let bottom = words(source, |_, _, descent| lines.iter().map(|line| line + descent).collect(), &tall);
    assert_eq!(top, ["one", "two", "three", "four"]);
    assert_eq!(bottom, ["one", "two", "three", "four"]);
}
