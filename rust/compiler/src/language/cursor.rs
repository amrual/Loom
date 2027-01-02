use super::units::{Units, is_name, length, trim};
use std::{collections::VecDeque, ops::Range};

#[derive(Clone, Copy, PartialEq)]
pub enum Context {
    Code,
    Text(usize),
    Comment,
}

pub struct Call {
    pub callee: String,
    pub start: usize,
    pub is_modifier: bool,
    pub argument: usize,
    pub label: Option<String>,
}

pub fn context(units: &Units, cursor: usize) -> Context {
    scan_context::<false>(units, cursor, |_| {})
}

fn scan_context<const SIGNATURE: bool>(units: &Units, cursor: usize, mut ignore: impl FnMut(Range<usize>)) -> Context {
    enum Region {
        Code,
        Interpolation { depth: usize, start: usize },
        Quoted(usize),
        Raw(usize),
    }
    let source = units.slice(0..cursor);
    let mut stack = vec![Region::Code];
    let mut i = 0;
    while i < source.len() {
        let c = u8::try_from(source[i]).unwrap_or_default();
        if !matches!(c, b'\n' | b'"' | b'(' | b')' | b'/' | b'\\') {
            i += 1;
            continue;
        }
        if c == b'\n' {
            if !matches!(stack.last(), Some(Region::Raw(_)))
                && !(SIGNATURE && matches!(stack.last(), Some(Region::Interpolation { .. })))
            {
                stack.clear();
                stack.push(Region::Code);
            }
            i += 1;
            continue;
        }
        let next = source.get(i + 1).and_then(|&u| u8::try_from(u).ok()).unwrap_or_default();
        let is_raw_quote = source[i..].starts_with(&[b'"' as u16; 3]);
        let mut region = stack.pop().unwrap_or(Region::Code);
        let mut opened = None;
        let mut step = 1;
        let mut is_closed = false;
        match &mut region {
            Region::Code | Region::Interpolation { .. } if c == b'/' && next == b'/' => {
                let Some(end) = source[i + 2..].iter().position(|&u| u == b'\n' as u16) else {
                    return Context::Comment;
                };
                step = 2 + end;
                ignore(i..i + step)
            }
            Region::Code | Region::Interpolation { .. } if c == b'/' && next == b'*' => {
                let Some(end) = source[i + 2..].windows(2).position(|w| w == [b'*' as u16, b'/' as u16]) else {
                    return Context::Comment;
                };
                step = 2 + end + 2;
                ignore(i..i + step)
            }
            Region::Code | Region::Interpolation { .. } if is_raw_quote => {
                opened = Some(Region::Raw(i));
                step = 3
            }
            Region::Code | Region::Interpolation { .. } if c == b'"' => opened = Some(Region::Quoted(i)),
            Region::Interpolation { depth, .. } if c == b'(' => *depth += 1,
            Region::Interpolation { depth, start } if c == b')' => {
                *depth -= 1;
                is_closed = *depth == 0;
                if is_closed {
                    ignore(*start..i + 1)
                }
            }
            Region::Quoted(_) if c == b'\\' && i + 1 < source.len() => {
                if next == b'(' {
                    opened = Some(Region::Interpolation { depth: 1, start: i })
                }
                step = if next == b'\n' { 1 } else { 2 }
            }
            Region::Quoted(start) if c == b'"' => {
                ignore(*start..i + 1);
                is_closed = true
            }
            Region::Raw(start) if is_raw_quote => {
                ignore(*start..i + 3);
                is_closed = true;
                step = 3
            }
            _ => {}
        }
        if !is_closed {
            stack.push(region)
        }
        stack.extend(opened);
        i += step
    }
    match stack.last() {
        Some(Region::Quoted(start) | Region::Raw(start)) => Context::Text(*start),
        _ => Context::Code,
    }
}

pub fn string_start(units: &Units, cursor: usize) -> usize {
    (0..cursor).rev().find(|&i| units.is(i, '"') && !units.is_escaped(i)).unwrap_or(0)
}

const CALL_WINDOW: usize = 4096;

pub fn signature_call(units: &Units, cursor: usize) -> Option<Call> {
    scanned_call(units, cursor, false)
}

fn scanned_call(units: &Units, cursor: usize, through_list: bool) -> Option<Call> {
    let mut ignored = VecDeque::<Range<usize>>::new();
    let context = scan_context::<true>(units, cursor, |range| {
        while ignored.back().is_some_and(|last| last.start >= range.start) {
            ignored.pop_back();
        }
        if ignored.len() == CALL_WINDOW {
            ignored.pop_front();
        }
        ignored.push_back(range)
    });
    let probe = match context {
        Context::Comment => return None,
        Context::Text(start) => start,
        Context::Code => cursor,
    };
    find_call(units, probe, through_list, Some(ignored.make_contiguous()))
}

pub fn enclosing_call(units: &Units, cursor: usize, through_list: bool) -> Option<Call> {
    let window = units.slice(cursor.saturating_sub(CALL_WINDOW)..cursor);
    let slash = b'/' as u16;
    let quote = b'"' as u16;
    if window.contains(&slash) && window.windows(2).any(|pair| pair == [slash, slash] || pair == [slash, b'*' as u16])
        || window.contains(&quote) && window.windows(3).any(|triple| triple == [quote, quote, quote])
    {
        return scanned_call(units, cursor, through_list);
    }
    find_call(units, cursor, through_list, None)
}

fn find_call(units: &Units, cursor: usize, through_list: bool, ignored: Option<&[Range<usize>]>) -> Option<Call> {
    let (mut parens, mut brackets, mut braces) = (0, 0, 0);
    let mut commas = 0;
    let mut argument = cursor;
    let mut in_string = false;
    let lower = cursor.saturating_sub(CALL_WINDOW);
    let code = units.masked(lower..cursor, ignored.unwrap_or_default());
    for (index, &unit) in code.iter().enumerate().rev() {
        let i = lower + index;
        let c = char::from_u32(unit.into()).unwrap_or(' ');
        if c == '"' {
            in_string ^= !units.is_escaped(i);
            continue;
        }
        if in_string {
            continue;
        }
        let is_outside = parens == 0 && brackets == 0 && braces == 0;
        match c {
            ')' => parens += 1,
            ']' => brackets += 1,
            '}' => braces += 1,
            '[' if brackets > 0 => brackets -= 1,
            '[' if !through_list => return None,
            '{' if braces > 0 => braces -= 1,
            '{' => return None,
            ',' if is_outside => {
                if commas == 0 {
                    argument = i + 1
                }
                commas += 1
            }
            '(' if is_outside => {
                if commas == 0 {
                    argument = i + 1
                }
                let end = units.callee_end(i, ignored);
                let chain = units.chain_before(end);
                if chain.is_empty() {
                    return None;
                }
                let callee = chain.join(".");
                let start = end - length(&callee);
                let segment = String::from_utf16_lossy(&code[argument - lower..]);
                let label = segment
                    .trim()
                    .split_once(':')
                    .map(|(name, _)| if ignored.is_some() { name.trim() } else { trim(name) });
                let is_label = |c: char| c.is_alphanumeric() || c == '_';
                let label = label.filter(|s| s.starts_with(is_label) && s.chars().all(is_name));
                return Some(Call {
                    is_modifier: chain.len() == 1 && start > 0 && units.is(start - 1, '.'),
                    callee,
                    start,
                    argument: commas,
                    label: label.map(str::to_owned),
                });
            }
            '(' if parens > 0 => parens -= 1,
            _ => {}
        }
    }
    None
}

pub fn receiver_call(units: &Units, closing: usize) -> Option<String> {
    let skip = |mut at: usize, letters: &[char]| {
        while at > 0 && letters.iter().any(|&c| units.is(at - 1, c)) {
            at -= 1
        }
        at
    };
    let mut ignored = Vec::new();
    scan_context::<true>(units, closing + 1, |range| ignored.push(range));
    let opening = |mut at: usize, open: char, close: char| {
        let mut depth = 0;
        let mut spans = ignored.iter().rev().peekable();
        while at > 0 {
            while spans.peek().is_some_and(|span| span.end > at) {
                spans.next();
            }
            if let Some(span) = spans.next_if(|span| span.end == at) {
                at = span.start;
                continue;
            }
            at -= 1;
            if units.is(at, close) {
                depth += 1
            } else if units.is(at, open) {
                depth -= 1;
                if depth == 0 {
                    return Some(at);
                }
            }
        }
        None
    };
    let after = skip(closing + 1, &[' ', '\t']);
    let last = after.checked_sub(1)?;
    let word = |at| Some(units.word_before(at)).filter(|s| !s.is_empty());
    if units.is(last, ')') {
        let spaces = [' ', '\t', '\n'];
        let mut open = opening(after, '(', ')')?;
        let name = word(open)?;
        let mut call = name.clone();
        while call != "Span" {
            let dot = skip(open - length(&call), &spaces);
            let end = units.callee_end(dot.saturating_sub(1), Some(&ignored));
            if dot == 0 || !units.is(dot - 1, '.') || end == 0 || !units.is(end - 1, ')') {
                return Some(name);
            }
            let Some((at, before)) = opening(end, '(', ')').and_then(|at| Some((at, word(at)?))) else {
                return Some(name);
            };
            (open, call) = (at, before);
        }
        return Some(call);
    }
    if !units.is(last, '}') {
        return None;
    }
    let before = skip(opening(after, '{', '}').unwrap_or(0), &[' ', '\t', '\n']);
    let ends_in_call = before > 0 && units.is(before - 1, ')');
    let header_end = if ends_in_call { opening(before, '(', ')')? } else { before };
    let mut depth = 0;
    let mut start = header_end;
    while start > 0 {
        let at = start - 1;
        if let Some(span) = ignored.iter().find(|span| span.contains(&at)) {
            start = span.start;
            continue;
        }
        let is = |letters: &[char]| letters.iter().any(|&c| units.is(at, c));
        if is(&['\n', '\r']) || depth == 0 && is(&['{', '}']) {
            break;
        }
        if is(&[')', ']']) {
            depth += 1
        } else if is(&['(', '[']) {
            depth -= 1
        }
        start = at
    }
    let header = units.text(start..header_end);
    if ["for ", "ForEach "].iter().any(|s| trim(&header).starts_with(s)) {
        return Some("for".into());
    }
    if ends_in_call {
        return receiver_call(units, before - 1);
    }
    word(before)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modifier_receivers_ignore_delimiters_in_strings_and_comments() {
        for (source, name) in [
            (r#"Span(")")"#, "Span"),
            (r#"Span(/* ) */ "x")"#, "Span"),
            (r#"Span("""a )""")"#, "Span"),
            (r#"Text { Span("}") }"#, "Text"),
            ("VStack { // }\n Text(\"x\") }", "VStack"),
            ("Text(value).font(size: max(12, size))", "font"),
        ] {
            let units = Units::new(source);
            assert_eq!(receiver_call(&units, units.len() - 1).as_deref(), Some(name), "{source}");
        }
    }

    #[test]
    fn enclosing_call_scans_raw_triple_quoted_strings() {
        for (source, expected, argument) in [
            ("Text(\"\"\"a \" (\"\"\", x", "Text", 1),
            ("Text(\"\"\"a (b\\\"\"\", x", "Text", 1),
            ("Text(\"\"\"\nfoo(bar", "Text", 0),
            ("Text(\"\"\"a \"b\" foo(bar", "Text", 0),
        ] {
            let units = Units::new(source);
            let call = enclosing_call(&units, units.len(), false).unwrap_or_else(|| panic!("no call for {source}"));
            assert_eq!((call.callee.as_str(), call.argument), (expected, argument), "{source}");
        }
    }
}
