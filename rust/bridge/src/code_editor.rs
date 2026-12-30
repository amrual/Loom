#![forbid(unsafe_code)]

use crate::{FAILED_ANSWER, LoomBridgeAnswer, bytes};
use loom_code_editor::{BracketSearch, CodeTyping, NsRange, Syntax};

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Span {
    location: usize,
    length: usize,
}

#[repr(C)]
pub struct Edit {
    text: LoomBridgeAnswer,
    range: Span,
    selection: Span,
    replaces: bool,
    ranged: bool,
    selects: bool,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Frame {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Brackets {
    index: usize,
    at: usize,
    depth: usize,
    step: u8,
}

pub const NO_EDIT: Edit = Edit {
    text: FAILED_ANSWER,
    range: Span { location: 0, length: 0 },
    selection: Span { location: 0, length: 0 },
    replaces: false,
    ranged: false,
    selects: false,
};

pub const NO_BRACKETS: Brackets = Brackets { index: 0, at: 0, depth: 0, step: 3 };

impl From<NsRange> for Span {
    fn from(range: NsRange) -> Self {
        Self { location: range.location, length: range.length }
    }
}

fn clamped(location: isize, length: isize, limit: usize) -> NsRange {
    let start = usize::try_from(location).unwrap_or(0).min(limit);
    NsRange::new(start, usize::try_from(length).unwrap_or(0).min(limit - start))
}

fn syntax(kind: u8) -> Syntax {
    match kind {
        0 => Syntax::Loom,
        1 => Syntax::Json,
        _ => Syntax::Plain,
    }
}

impl From<Brackets> for BracketSearch {
    fn from(search: Brackets) -> Self {
        match search.step {
            0 => Self::Start,
            1 => Self::Asks { index: search.index, at: search.at, depth: search.depth },
            2 => Self::Found(search.index, search.at),
            _ => Self::Missing,
        }
    }
}

impl From<BracketSearch> for Brackets {
    fn from(search: BracketSearch) -> Self {
        match search {
            BracketSearch::Start => Self::default(),
            BracketSearch::Asks { index, at, depth } => Self { index, at, depth, step: 1 },
            BracketSearch::Found(open, close) => Self { index: open, at: close, depth: 0, step: 2 },
            BracketSearch::Missing => NO_BRACKETS,
        }
    }
}

pub fn text_brackets(text: &[u16], caret: isize, search: Brackets, is_ignored: bool) -> Brackets {
    let caret = clamped(caret, 0, text.len()).location;
    CodeTyping::new(text, Syntax::Loom).brackets(caret, search.into(), is_ignored).into()
}

pub fn typing(kind: u8, action: u8, text: &[u16], place: (isize, isize), typed: &str) -> Edit {
    let typing = CodeTyping::new(text, syntax(kind));
    let range = clamped(place.0, place.1, text.len());
    let edit = match action {
        0 => typing.insertion(typed, range.location),
        1 => typing.newline(range.location),
        2 => loom_code_editor::CodeEdit { range: typing.empty_pair(range.location), ..Default::default() },
        3 => typing.comment_toggle(range),
        _ => typing.library_import(typed, range),
    };
    Edit {
        replaces: edit.text.is_some(),
        ranged: edit.range.is_some(),
        selects: edit.selection.is_some(),
        range: edit.range.unwrap_or_default().into(),
        selection: edit.selection.unwrap_or_default().into(),
        text: edit.text.map_or(FAILED_ANSWER, |text| bytes(|| Some(text.into_bytes()))),
    }
}

fn scan(mut output: &mut [u8], names: impl Iterator<Item = (u8, String)>) -> bool {
    use std::io::Write;
    for (kind, name) in names {
        let Ok(length) = u32::try_from(name.len()) else { return false };
        if output.write_all(&[kind]).is_err() || output.write_all(&length.to_le_bytes()).is_err() || output.write_all(name.as_bytes()).is_err() {
            return false;
        }
    }
    output.write_all(&[0]).is_ok()
}

pub fn colors(limit: u64, input: &[u8], output: &mut [u8]) -> bool {
    use loom_code_editor::{InlineColor, color_tokens};
    let Ok(text) = str::from_utf8(input) else { return false };
    let names = color_tokens(text, limit as usize).into_iter().map(|color| match color {
        InlineColor::Token(name) => (1, name),
        InlineColor::Hex(name) => (2, name),
    });
    scan(output, names)
}

pub fn images(limit: u64, input: &[u8], output: &mut [u8]) -> bool {
    let Ok(text) = str::from_utf8(input) else { return false };
    scan(output, loom_code_editor::image_calls(text, limit as usize).into_iter().map(|name| (1, name)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_search_that_names_a_place_outside_the_text_finds_nothing() {
        let text: Vec<_> = "()".encode_utf16().collect();
        let next = |search, is_ignored| text_brackets(&text, 0, search, is_ignored);
        let asked = next(Brackets::default(), false);
        assert_eq!((asked.step, next(next(asked, false), false)), (1, Brackets { index: 0, at: 1, depth: 0, step: 2 }));
        assert_eq!(next(asked, true).step, 3);
        assert_eq!(next(Brackets { index: 9, at: usize::MAX, depth: 1, step: 1 }, false).step, 3);
        assert_eq!(next(Brackets { at: usize::MAX, ..asked }, false), NO_BRACKETS);
        assert_eq!(next(Brackets { depth: usize::MAX, ..asked }, false), NO_BRACKETS);
    }
}

pub use loom_code_editor::palette;

pub fn chrome(dark: bool) -> LoomBridgeAnswer {
    use loom_compiler::{Record, Value, json};
    bytes(|| {
        let mut colors = Record::empty();
        for (name, color) in palette::chrome_colors(dark) {
            let mut value = Record::empty();
            value.set("hex", Value::Int(color.hex as i64));
            value.set("alpha", Value::Double(color.alpha));
            colors.set(name, Value::Record(value));
        }
        let mut text = String::new();
        json::write_value(&Value::Record(colors), &mut text);
        Some(text.into_bytes())
    })
}

pub fn format_hex(r: f64, g: f64, b: f64, alpha: f64) -> LoomBridgeAnswer {
    bytes(|| Some(palette::format_hex(r, g, b, alpha).into_bytes()))
}

#[cfg(not(feature = "language-server"))]
#[allow(dead_code, unused_imports)]
#[path = "../../tools/src/preview/swift.rs"]
pub(crate) mod swift;
#[cfg(not(feature = "language-server"))]
use swift::double_description;
#[cfg(not(feature = "language-server"))]
#[allow(dead_code)]
#[path = "../../tools/src/editor_window/literal_prefix.rs"]
mod literals;
#[cfg(feature = "language-server")]
use loom_tools::editor_window as literals;

pub fn literal(limit: u64, input: &[u8]) -> LoomBridgeAnswer {
    bytes(|| literals::packet_literal(input, limit.try_into().ok()?))
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct LineInfo {
    count: usize,
    length: usize,
    non_ascii: bool,
}

pub fn line_starts(text: &str, starts: &mut [usize]) -> LineInfo {
    let mut count = 0;
    let (length, non_ascii) = loom_code_editor::LineOffsetIndex::scan(text.encode_utf16(), |start| {
        if let Some(out) = starts.get_mut(count) {
            *out = start;
        }
        count += 1;
    });
    LineInfo { count, length, non_ascii }
}

pub fn line_edit(starts: &mut [usize], length: usize, range: Span, replacement: &str, new_length: usize) -> LineInfo {
    let range = NsRange::new(range.location, range.length);
    let Some(non_ascii) = loom_code_editor::LineOffsetIndex::adjust(starts, length, range, replacement.encode_utf16(), new_length) else {
        return LineInfo::default();
    };
    LineInfo { count: starts.len(), length: new_length, non_ascii }
}
