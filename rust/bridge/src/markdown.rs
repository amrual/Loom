#![forbid(unsafe_code)]

use crate::{LoomBridgeAnswer, bytes};
use loom_text_tools::{MarkdownSearch, parse_marked_text, single_bold};
use std::ops::Range;

fn text(input: &[u8]) -> Option<&str> {
    u32::try_from(input.len()).ok()?;
    str::from_utf8(input).ok()
}

struct Output<'a>(&'a mut [u8]);

impl Output<'_> {
    fn number(&mut self, value: usize) {
        self.put(&(value as u32).to_le_bytes());
    }

    fn range(&mut self, range: Range<usize>) {
        self.number(range.start);
        self.number(range.len());
    }

    fn string(&mut self, text: &str) {
        self.number(text.len());
        self.put(text.as_bytes());
    }

    fn put(&mut self, bytes: &[u8]) {
        let (place, rest) = std::mem::take(&mut self.0).split_at_mut(bytes.len());
        place.copy_from_slice(bytes);
        self.0 = rest;
    }
}

pub(crate) fn search(options: u64) -> MarkdownSearch {
    if options & 2 != 0 {
        MarkdownSearch::Unicode17
    } else if options & 4 != 0 {
        MarkdownSearch::Unicode15
    } else {
        MarkdownSearch::Unicode16
    }
}

fn inline_bold(text: &str, search: MarkdownSearch) -> Option<([&[u8]; 3], Range<usize>)> {
    fn plain(bytes: &[u8]) -> (&[u8], &[u8]) {
        let n = bytes
            .iter()
            .position(|&b| matches!(b, b'*' | b'['))
            .unwrap_or(bytes.len());
        bytes.split_at(n)
    }

    let (prefix, rest) = plain(text.as_bytes());
    let (body, rest) = plain(rest.strip_prefix(b"**")?);
    let suffix = rest.strip_prefix(b"**")?;
    if body.is_empty()
        || suffix.first().is_some_and(|b| !b.is_ascii())
        || !plain(suffix).1.is_empty()
    {
        return None;
    }
    let parts = [prefix, body, suffix];
    if text.is_ascii() {
        return Some((parts, prefix.len()..prefix.len() + body.len()));
    }
    let (before, marked) = text.split_at(prefix.len());
    let (_, units) = single_bold(&marked[..marked.len() - suffix.len()], true, search)?;
    let start = before.encode_utf16().count();
    Some((parts, start..start + units))
}

pub(crate) fn parse(options: u64, input: &[u8], output: &mut [u8]) -> bool {
    let Some(text) = text(input) else {
        return false;
    };
    let bold = options & 1 != 0;
    let search = search(options);
    if let Some((body, units)) = single_bold(text, bold, search) {
        if output.len() < 20 + body.len() {
            return false;
        }
        let mut out = Output(output);
        out.string(body);
        out.number(1);
        out.range(0..units);
        out.number(0);
        return true;
    }
    if bold
        && (6..=15).contains(&input.len())
        && let Some(([prefix, body, suffix], range)) = inline_bold(text, search)
    {
        let count = input.len() - 4;
        if output.len() < 20 + count {
            return false;
        }
        let mut out = Output(output);
        out.number(count);
        out.put(prefix);
        out.put(body);
        out.put(suffix);
        out.number(1);
        out.range(range);
        out.number(0);
        return true;
    }
    let parsed = parse_marked_text(text, bold, search);
    if output.len()
        < 12 + parsed.text.len()
            + 8 * parsed.bold.len()
            + 12 * parsed.links.len()
            + parsed
                .links
                .iter()
                .map(|link| link.target.len())
                .sum::<usize>()
    {
        return false;
    }
    let mut out = Output(output);
    out.string(&parsed.text);
    out.number(parsed.bold.len());
    for range in parsed.bold {
        out.range(range);
    }
    out.number(parsed.links.len());
    for link in parsed.links {
        out.range(link.range);
        out.string(&link.target);
    }
    true
}

pub(crate) fn run_flags(style: u8) -> u16 {
    let (bold, italic, strike, spoiler, code) = loom_runtime::span_storage::inline_style(style);
    u16::from(italic)
        | u16::from(code) << 1
        | u16::from(strike) << 5
        | u16::from(code) << 7
        | u16::from(spoiler) << 8
        | u16::from(bold) << 14
}

pub(crate) fn rich(options: u64, input: &[u8]) -> LoomBridgeAnswer {
    use loom_runtime::span_storage::inline_marked;
    let Some(source) = text(input) else { return crate::REFUSED_ANSWER };
    if options == 1 && !inline_marked(source) {
        return LoomBridgeAnswer::empty(crate::DONE);
    }
    if options >= 2 {
        let marked = match options {
            2 => inline_marked(source) || source.contains('\u{1fef}'),
            3 => source.contains(['[', '*']),
            4 => source.contains('['),
            _ => return crate::REFUSED_ANSWER,
        };
        return LoomBridgeAnswer { reason: u32::from(marked), ..LoomBridgeAnswer::empty(crate::DONE) };
    }
    bytes(|| {
        let parsed = loom_runtime::span_storage::rich_markdown(source).ok()?;
        let runs = parsed.runs();
        let mut data = Vec::with_capacity(12 + parsed.text.len() + 14 * runs.len());
        fn string(data: &mut Vec<u8>, value: &str) {
            data.extend((value.len() as u32).to_le_bytes());
            data.extend_from_slice(value.as_bytes());
        }
        string(&mut data, &parsed.text);
        data.extend((parsed.links.len() as u32).to_le_bytes());
        for target in &parsed.links {
            string(&mut data, target);
        }
        data.extend((runs.len() as u32).to_le_bytes());
        for (range, flags, link) in runs {
            data.extend(range.start.to_le_bytes());
            data.extend((range.end - range.start).to_le_bytes());
            data.extend(run_flags(flags).to_le_bytes());
            data.extend(link.map_or(0, |n| n + 1).to_le_bytes());
        }
        Some(data)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_matches_parse_marked_and_keeps_short_output_untouched() {
        let cases = [
            "**bold text**",
            "**текст😀東京**",
            "****",
            "*****",
            "**a** **b**",
            "**abc[foo](bar)xyz**",
            "**",
            "a **b** c",
            "",
            "a **bold** word",
            "a **bold** words",
            "**bold** suffix",
            "prefix **bold**",
            "*a **b** c",
            "a ***b** c",
            "a **** c",
            "a **b*** c",
            "a **b** c*",
            "a **b** c **d**",
            "[a **b** c](d)",
            "a **[b](x)** c",
            "a **b** [c](d)",
            "а **я** б",
            "你 **好**",
            "Hi **🍉**!",
            "🌐 **аб**",
            "x **\u{301}a**",
            "x **a**\u{1acf}",
            "x **\u{1171e}a**",
            "😀 **b** c",
            "a **😀** c",
            "a **b**\u{301}c",
            "[a](b)",
            "**a*b**",
            "**[a](b)**",
            "**\u{301}a**",
            "**\u{903}**",
            "**\u{903}\u{600}**",
            "**\u{1acf}a**",
            "**\u{1171e}a**",
        ];
        for text in cases {
            for options in [0, 1, 2, 3, 4, 5] {
                let expected =
                    loom_text_tools::parse_marked(text, options & 1 != 0, search(options));
                let mut want = Vec::new();
                want.extend((expected.text.len() as u32).to_le_bytes());
                want.extend_from_slice(expected.text.as_bytes());
                want.extend((expected.bold.len() as u32).to_le_bytes());
                for range in expected.bold {
                    want.extend((range.start as u32).to_le_bytes());
                    want.extend((range.len() as u32).to_le_bytes());
                }
                want.extend((expected.links.len() as u32).to_le_bytes());
                for link in expected.links {
                    want.extend((link.range.start as u32).to_le_bytes());
                    want.extend((link.range.len() as u32).to_le_bytes());
                    want.extend((link.target.len() as u32).to_le_bytes());
                    want.extend_from_slice(link.target.as_bytes());
                }
                let mut short = vec![0xAA; want.len() - 1];
                assert!(!parse(options, text.as_bytes(), &mut short), "{text:?}");
                assert!(short.iter().all(|&byte| byte == 0xAA), "{text:?}");
                let mut exact = vec![0xAA; want.len()];
                assert!(parse(options, text.as_bytes(), &mut exact), "{text:?}");
                assert_eq!(exact, want, "{text:?}");
            }
        }
    }

    #[test]
    fn refuses_invalid_text() {
        assert!(!parse(1, &[0xff], &mut [0; 16]));
    }

    #[test]
    fn link_marks_fit_without_touching_the_unused_bytes() {
        let text = b"[]()[]()".map(u16::from);
        let marks = |code: &[[usize; 2]]| {
            let mut fields = Vec::new();
            loom_text_tools::each_mark_with_edges(&text, code, |mark| {
                fields.push([mark.open, mark.close, mark.target.start, mark.target.len(), mark.end]);
            });
            fields
        };
        assert_eq!(marks(&[]), [[0, 1, 3, 0, 3], [4, 5, 7, 0, 7]]);
        assert_eq!(marks(&[[0, 4]]), [[4, 5, 7, 0, 7]]);
        let mut output = [0xa5; 32];
        assert!(!parse(1, b"[ab](cd)", &mut output[..27]));
        assert_eq!(output, [0xa5; 32]);
        assert!(parse(1, b"[ab](cd)", &mut output));
        assert_eq!(&output[..4], &2_u32.to_le_bytes());
        assert_eq!(&output[4..6], b"ab");
        let fields = [0_u32, 1, 0, 2, 2].map(u32::to_le_bytes);
        assert_eq!(&output[6..26], fields.as_flattened());
        assert_eq!(&output[26..28], b"cd");
        assert_eq!(&output[28..], &[0xa5; 4]);
    }
}
