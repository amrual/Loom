use super::{Error, TableRange, desktop_quotes, desktop_rows, resources};
use crate::desktop::text::{self, LoomTextRow, Typed};
use loom_render::{
    page_text::{FieldLines, LINE_BREAKS},
    text::{FirstLineIndent, LineGrid},
};
use safer_ffi::prelude::*;
use std::cell::RefCell;

#[derive_ReprC]
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct LoomLayAsk {
    pub width: f64,
    pub indent: f64,
    pub line_height: f64,
    pub limit: u32,
    pub cut: u8,
    pub indents_from_right: bool,
    pub editing: bool,
    pub in_field: bool,
}

#[derive_ReprC]
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct LoomLayQuote {
    pub start: u32,
    pub end: u32,
    pub space: f64,
    pub title: f64,
    pub header: bool,
}

#[derive_ReprC]
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct LoomLaidQuote {
    pub quote: u32,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[derive_ReprC]
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct LoomLaidLine {
    pub row: LoomTextRow,
    pub right_to_left: bool,
    pub x: f64,
    pub baseline: f64,
    pub advance: f64,
    pub trailing: f64,
    pub ascent: f64,
    pub descent: f64,
}

#[derive_ReprC]
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct LoomLaidText {
    pub lines: u32,
    pub width: f64,
    pub height: f64,
    pub advance: f64,
    pub ascent: f64,
    pub descent: f64,
    pub lower: f64,
    pub upper: f64,
    pub ellipsis: u32,
    pub boxes: u32,
    pub truncated: bool,
    pub runs_right_to_left: bool,
}

thread_local! {
    static SHAPES: RefCell<(u64, resources::Paragraphs)> = RefCell::default();
}

fn face(typed: &Typed) -> resources::Face<'_> {
    resources::Face { family: &typed.family, size: typed.size, weight: typed.weight, flags: typed.flags, color: 255 }
}

#[ffi_export]
pub fn loom_text_lay(
    ask: LoomLayAsk,
    quotes: c_slice::Ref<'_, LoomLayQuote>,
    mut lines: c_slice::Mut<'_, LoomLaidLine>,
    mut boxes: c_slice::Mut<'_, LoomLaidQuote>,
) -> LoomLaidText {
    let (text, typed, base) = text::typed();
    SHAPES.with_borrow_mut(|(seen, cache)| {
        let current = text::generation();
        if *seen != current {
            (*seen, *cache) = (current, Default::default());
        }
        let Some(base) = base.as_ref().or_else(|| typed.first().map(|(_, style)| style)) else { return LoomLaidText::default() };
        let spans = typed
            .iter()
            .map(|(range, style)| {
                let bytes = TableRange { start: range.start as u32, count: range.len() as u32 };
                resources::Span { bytes, face: face(style), gap: style.gap, kern: style.kern, attachment: style.attachment }
            })
            .collect();
        lay(cache, &text, spans, face(base), ask, &quotes, &mut lines, &mut boxes).unwrap_or_else(|_| {
            if let Some(line) = lines.first_mut() {
                *line = LoomLaidLine::default();
            }
            LoomLaidText { lines: 1, lower: 1., ellipsis: u32::MAX, ..Default::default() }
        })
    })
}

fn quoted(text: &str, asked: &[LoomLayQuote]) -> Vec<desktop_quotes::Quoted<'static>> {
    if asked.is_empty() {
        return Vec::new();
    }
    let units = |(at, c): (usize, char)| (0..c.len_utf16()).map(move |unit| (if unit == 0 { at } else { at + c.len_utf8() }) as u32);
    let offsets: Vec<u32> = text.char_indices().flat_map(units).collect();
    let byte = |unit: u32| offsets.get(unit as usize).copied().unwrap_or(text.len() as u32);
    asked
        .iter()
        .map(|quote| {
            let start = byte(quote.start);
            let bytes = TableRange { start, count: byte(quote.end).saturating_sub(start) };
            desktop_quotes::Quoted { bytes, quote: desktop_quotes::Quote::measured(quote.space, quote.header) }
        })
        .collect()
}

fn lay<'a>(
    cache: &mut resources::Paragraphs,
    text: &str,
    spans: Vec<resources::Span<'a>>,
    base: resources::Face<'a>,
    ask: LoomLayAsk,
    asked: &[LoomLayQuote],
    lines: &mut [LoomLaidLine],
    boxes: &mut [LoomLaidQuote],
) -> Result<LoomLaidText, Error> {
    use desktop_rows::{Cut, Flow};
    let cut = [Cut::End, Cut::Middle, Cut::Start, Cut::Balance, Cut::Clip].get(usize::from(ask.cut)).copied().unwrap_or(Cut::End);
    let limit = match ask.limit {
        0 if matches!(cut, Cut::Middle | Cut::Start) => 1,
        0 => usize::MAX,
        limit => limit as usize,
    };
    let width = ask.width.max(0.);
    let parts = quoted(text, asked);
    let quotes = desktop_quotes::Quotes { ranges: &parts, length: text.len() as u32 };
    let indent = FirstLineIndent::new(if parts.is_empty() { ask.indent } else { 0. }, width, ask.indents_from_right);
    let mut laid = desktop_rows::faces(cache, text, spans, base, width, indent, quotes, limit, cut, Flow::Page(None))?;
    let metrics = base.metrics()?;
    let (ascent, descent) = (f64::from(metrics.ascent), f64::from(metrics.descent));
    let line_height = if ask.in_field {
        laid.grid = FieldLines::grid(ascent, descent);
        laid.grid.advance()
    } else if ask.line_height >= 0. {
        laid.grid = LineGrid::fixed_height(ascent, descent, ask.line_height);
        ask.line_height
    } else {
        (ascent + descent).floor()
    };
    let advances = desktop_rows::advances(cache, text, &laid)?;
    if !parts.is_empty() {
        laid.quote(quotes, asked.iter().map(|quote| quote.title), width, line_height, limit, cut, &advances)?;
    }
    let rows = if text.is_empty() { 0 } else { laid.rows.len() };
    let truncated = if parts.is_empty() { laid.truncated(text) } else { laid.stops_short(text, limit) };
    let opens_line = ask.editing && text.ends_with(LINE_BREAKS) && !truncated && rows < limit;
    let count = rows + usize::from(opens_line);
    let mut answer = LoomLaidText {
        lines: count as u32,
        advance: laid.grid.advance(),
        ascent,
        descent,
        lower: 1.,
        ellipsis: u32::MAX,
        truncated,
        ..Default::default()
    };
    let Some(lines) = lines.get_mut(..count) else { return Ok(answer) };
    let inset = if parts.is_empty() { desktop_rows::Inset::First(indent.width()) } else { desktop_rows::Inset::Quotes(quotes) };
    let room = desktop_rows::Room { width, inset, limit, cut };
    let reach = desktop_rows::reach(cache, text, &laid, room, &advances)?;
    answer.width = reach.width;
    answer.ellipsis = reach.ellipsis.unwrap_or(u32::MAX);
    let opened = if opens_line { answer.advance } else { 0. };
    answer.height = laid.quotes.as_ref().map_or(answer.advance * count.max(1) as f64, |quotes| quotes.size.height + opened);
    if let Some(quotes) = &laid.quotes {
        for (answered, part) in boxes.iter_mut().zip(&quotes.boxes) {
            let loom_render::Frame { x, y, width, height } = part.frame;
            *answered = LoomLaidQuote { quote: part.part as u32, x, y, width, height };
            answer.boxes += 1;
        }
    }
    if let Some([lower, upper]) = reach.served.filter(|_| ask.indent == 0. && !ask.editing) {
        (answer.lower, answer.upper) = (lower, upper);
    }
    let heights = laid.line_metrics()?;
    for (index, (line, row)) in lines.iter_mut().zip(&laid.rows).enumerate() {
        let cut = row.cut.unwrap_or(TableRange { start: 0, count: 0 });
        let origin = laid.quotes.as_ref().map_or_else(
            || [if index == 0 && !ask.indents_from_right { indent.width() } else { 0. }, laid.grid.baseline(index)],
            |quotes| quotes.bands[index].origin,
        );
        let end = row.bytes.start + row.bytes.count;
        let right_to_left = text::loom_text_right_to_left(laid.block.handle(), index as u32);
        answer.runs_right_to_left |= right_to_left;
        *line = LoomLaidLine {
            row: LoomTextRow {
                start: row.bytes.start,
                end: if row.cut.is_some() {
                    loom_render::text::line_end(text, row.bytes.start as usize, end as usize) as u32
                } else {
                    end
                },
                head: cut.start,
                tail: cut.start + cut.count,
                cut: row.cut.is_some(),
                ..Default::default()
            },
            right_to_left,
            x: origin[0],
            baseline: origin[1],
            advance: advances[index][0],
            trailing: advances[index][1],
            ascent: heights[index].0,
            descent: heights[index].1,
        };
    }
    if opens_line && let Some(line) = lines.last_mut() {
        let (start, end) = (text.len() as u32, text.len() as u32);
        *line = LoomLaidLine {
            row: LoomTextRow {
                start,
                end,
                ..Default::default()
            },
            baseline: laid.grid.baseline(rows),
            ascent,
            descent,
            ..Default::default()
        };
    }
    if ask.editing {
        let starts: Vec<_> = lines.iter().map(|line| line.row.start).collect();
        for (line, rtl) in lines.iter_mut().zip(FieldLines::paragraph_directions(text, starts.into_iter())) {
            line.right_to_left = rtl;
        }
    }
    Ok(answer)
}

#[cfg(all(test, feature = "capture"))]
#[path = "desktop_quote_block_tests.rs"]
mod quote_block_tests;

#[cfg(all(test, feature = "capture"))]
#[path = "desktop_typeset_block_tests.rs"]
mod block_tests;

#[cfg(all(test, feature = "capture"))]
mod tests {
    use super::*;
    use crate::desktop::text::{loom_text_base, loom_text_begin, loom_text_features, loom_text_span, tests::install_bundled};

    #[test]
    fn shapes_are_dropped_when_the_fonts_change() {
        install_bundled();
        let lay = |text: &std::ffi::CStr| {
            loom_text_begin();
            loom_text_span(text.into(), c".SystemUIFont".into(), 14., 400., 0, 0xff, 0., 0.);
            loom_text_base(c".SystemUIFont".into(), 14., 400., 0, 0xff);
            let mut lines = [LoomLaidLine::default(); 4];
            let ask = LoomLayAsk { width: 400., line_height: -1., ..Default::default() };
            assert_eq!(loom_text_lay(ask, [].as_slice().into(), lines.as_mut_slice().into(), [].as_mut_slice().into()).lines, 1);
        };
        let held = |part| SHAPES.with_borrow(|shapes| shapes.1.holds(part));
        lay(c"zebra");
        lay(c"quartz");
        assert!(held("zebra") && held("quartz"));
        loom_text_features(9, c"tnum".into());
        lay(c"vault");
        assert!(held("vault") && !held("zebra") && !held("quartz"));
    }

    #[test]
    fn a_line_counts_utf8_bytes_and_leaves_out_only_its_final_newline() {
        install_bundled();
        let lay = |text: &std::ffi::CStr, limit, cut, width| {
            loom_text_begin();
            loom_text_span(text.into(), c".SystemUIFont".into(), 14., 400., 0, 0xff, 0., 0.);
            loom_text_base(c".SystemUIFont".into(), 14., 400., 0, 0xff);
            let mut lines = [LoomLaidLine::default(); 8];
            let ask = LoomLayAsk { width, line_height: -1., limit, cut, editing: true, ..Default::default() };
            let count = loom_text_lay(ask, [].as_slice().into(), lines.as_mut_slice().into(), [].as_mut_slice().into()).lines;
            lines[..count as usize].to_vec()
        };
        let ends = |text| {
            lay(text, 0, 0, 400.)
                .iter()
                .map(|line| (line.row.start, line.row.end))
                .collect::<Vec<_>>()
        };
        assert_eq!(ends(c"a😀e\u{301}\r\n\n漢\n"), [(0, 9), (10, 10), (11, 14), (15, 15)]);
        assert_eq!(ends(c"a\n\nbcd\r"), [(0, 1), (2, 2), (3, 7), (7, 7)]);
        let cut = lay(c"😀😀😀😀😀😀😀😀", 1, 1, 60.);
        let line = &cut[0];
        assert!(
            line.row.cut
                && 0 < line.row.head
                && line.row.head < line.row.tail
                && line.row.tail < 32
        );
        assert!(
            [line.row.start, line.row.head, line.row.tail, line.row.end]
                .iter()
                .all(|at| at % 4 == 0)
        );
    }

    #[test]
    fn a_quoted_text_stays_in_its_room() {
        install_bundled();
        let base = resources::Face { family: ".SystemUIFont", size: 13., weight: 400., flags: 0, color: 255 };
        let span = |start: usize, end: usize, attachment| {
            let bytes = TableRange { start: start as u32, count: (end - start) as u32 };
            resources::Span { bytes, face: base, gap: 0., kern: 0., attachment }
        };
        let laid = |text: &str, spans, quote: LoomLayQuote, ask| {
            let mut lines = [LoomLaidLine::default(); 8];
            let answer = lay(&mut Default::default(), text, spans, base, ask, &[quote], &mut lines, &mut [Default::default(); 1]).unwrap();
            (answer, lines)
        };
        let picture = "\u{fffc}";
        for (space, width, limit, cut, expected) in [(0., 100., 0, 1, 31.), (10., 60., 1, 2, 51.), (40., 140., 0, 1, 111.), (4., 45., 1, 0, 39.)] {
            let ask = LoomLayAsk { width, line_height: -1., limit, cut, ..Default::default() };
            let quote = LoomLayQuote { start: 0, end: 1, space, ..Default::default() };
            let (answer, lines) = laid(picture, vec![span(0, 3, Some(250.))], quote, ask);
            assert!(answer.truncated && lines[0].row.cut);
            assert_eq!(
                (
                    answer.lines,
                    lines[0].row.head,
                    lines[0].row.tail,
                    answer.width
                ),
                (1, 0, 3, expected)
            );
        }
        let text = "extraordinarily the кто-то the\nfox";
        let quote = LoomLayQuote { start: 0, end: 34, space: 10., ..Default::default() };
        let ask = LoomLayAsk { width: 180., line_height: -1., ..Default::default() };
        assert_eq!(laid(text, vec![span(0, text.len(), None)], quote, ask).0.width, 180.);
        let (first, rest) = ("עולם quick\ta … שלום incomprehensibilities ", "brown the fox");
        let text = format!("{first}{rest}");
        let quote = LoomLayQuote { start: first.encode_utf16().count() as u32, end: text.encode_utf16().count() as u32, space: 4., ..Default::default() };
        let ask = LoomLayAsk { width: 100., line_height: -1., ..Default::default() };
        let (answer, lines) = laid(&text, vec![span(0, first.len(), None), span(first.len(), text.len(), None)], quote, ask);
        assert_eq!(lines[1].row.start, 17);
        assert!(
            lines[..answer.lines as usize]
                .iter()
                .filter(|line| line.row.end <= 30)
                .all(|line| line.advance - line.trailing <= 100.)
        );
    }

    #[test]
    fn a_grown_text_shapes_only_its_new_end() {
        text::tests::install_bundled();
        let base = resources::Face { family: ".SystemUIFont", size: 14., weight: 400., flags: 0, color: 255 };
        for (quoted, head) in [(false, "Answer:\n"), (true, "Quoted:\n")] {
            let mut cache = resources::Paragraphs::default();
            let mut body = String::from("opening");
            let mut lines = vec![LoomLaidLine::default(); 512];
            let mut boxes = vec![LoomLaidQuote::default(); 1];
            for step in 0..90 {
                body += [" words", " keep", " coming", " into", " this", " reply"][step % 6];
                let text = format!("{head}{body}");
                let spans = vec![resources::Span { bytes: TableRange { start: 0, count: text.len() as u32 }, face: base, gap: 0., kern: 0., attachment: None }];
                let asked = [LoomLayQuote { start: head.len() as u32, end: text.len() as u32, space: 4., ..Default::default() }];
                let ask = LoomLayAsk { width: 300., line_height: -1., ..Default::default() };
                text::SHAPED.take();
                let answer = lay(&mut cache, &text, spans, base, ask, &asked[..usize::from(quoted)], &mut lines, &mut boxes).unwrap();
                assert_eq!(answer.boxes, u32::from(quoted));
                let shaped = text::SHAPED.take();
                if step < 30 {
                    continue;
                }
                let end = &text[text.len() - 120..];
                assert!(!shaped.is_empty() && shaped.iter().all(|part| end.contains(part.trim_end())), "{quoted} {step} {shaped:?}");
            }
        }
    }
}
