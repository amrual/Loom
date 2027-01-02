use super::{frame::Writer, input::*, selection::without};
use loom_runtime::{controls::shown_text, session::Input};
use std::ops::Range;

const SELECTS: u8 = 1;
const NAMES_LINK: u8 = 2;
const HOLDS_SELECTION: u8 = 4;
const SELECTION_ONLY: u8 = 8;

fn span(value: Input<'_>) -> Option<Range<usize>> {
    let &[start, length] = list(value)? else { return None };
    let start: usize = integer(start)?;
    Some(start..start.checked_add(integer(length)?)?)
}

pub(super) fn answer(request: &[Input<'_>]) -> Option<Option<Vec<u8>>> {
    match request {
        [Input::Text("textMenu"), args @ ..] => Some(menu(args)),
        _ => None,
    }
}

pub(super) fn held(range: &Range<usize>, selected: &str, link: Option<&str>, selection_only: bool) -> Option<Vec<u8>> {
    let mut w = Writer(Vec::new());
    for _ in 0..2 {
        w.count(2)?;
        w.count(range.start)?;
        w.count(range.len())?;
    }
    let named = if link.is_some() { NAMES_LINK } else { 0 };
    w.byte(HOLDS_SELECTION | named | if selection_only { SELECTION_ONLY } else { 0 })?;
    w.string(selected)?;
    w.string(link.unwrap_or_default())?;
    Some(w.0)
}

fn linked(link: Input<'_>) -> Option<(Option<Range<usize>>, Option<&str>)> {
    Some(match link {
        Input::Null => (None, None),
        Input::List(&[range, header]) => (
            if matches!(range, Input::Null) { None } else { Some(span(range)?) },
            if let Input::Text(header) = header { Some(header) } else { None },
        ),
        _ => return None,
    })
}

pub(super) fn link_name<'a>(text: &'a str, link: Input<'a>) -> Option<Option<&'a str>> {
    let (range, header) = linked(link)?;
    Some(range.and_then(|range| shown_text::copy(text, range, true)).or(header))
}

pub(super) fn menu(args: &[Input<'_>]) -> Option<Vec<u8>> {
    menu_without(args, &[])
}

/// `covered` is what a spoiler still hides, in UTF-16 units: none of it is copied or named.
pub(super) fn menu_without(args: &[Input<'_>], covered: &[Range<usize>]) -> Option<Vec<u8>> {
    let &[Input::Text(text), Input::Bool(anywhere), selected, link, word, Input::Bool(selection_only), Input::Bool(paragraph), Input::Bool(disabled), Input::Bool(selectable)] = args else {
        return None;
    };
    let native = paragraph || selection_only;
    if native && disabled { return None }
    let length = text.encode_utf16().count();
    let held = |value| span(value).filter(|range| !range.is_empty() && range.end <= length);
    let copy = |range: &Range<usize>| without(range.clone(), covered).into_iter().map(|part| shown_text::copy(text, part, true)).collect::<Option<String>>();
    let (linked, header) = linked(link)?;
    let selected = held(selected);
    let selects = selectable && selected.is_none();
    let range = if selected.is_some() {
        selected
    } else if !matches!(link, Input::Null) {
        linked.clone()
    } else if anywhere {
        held(word)
    } else {
        return None;
    };
    let copied = match &range { Some(range) => Some(copy(range)?), None => None };
    if !covered.is_empty() && copied.as_deref() == Some("") { return None }
    let name = linked.as_ref().and_then(&copy).or_else(|| header.map(str::to_owned));
    let selects = if selects && range.is_some() { SELECTS } else { 0 };
    let attributed = range.clone().or_else(|| (!native && header.is_none()).then_some(0..length));
    let attributed = attributed.filter(|range| covered.iter().all(|hidden| hidden.end <= range.start || hidden.start >= range.end));

    let mut w = Writer(Vec::new());
    for range in [range, attributed] {
        w.count(if range.is_some() { 2 } else { 0 })?;
        if let Some(range) = range {
            w.count(range.start)?;
            w.count(range.len())?;
        }
    }
    let named = if name.is_some() { NAMES_LINK } else { 0 };
    w.byte(selects | named | if selection_only { SELECTION_ONLY } else { 0 })?;
    let fallback = if selection_only { Some(String::new()) } else { copy(&(0..length)) };
    w.string(&copied.or_else(|| header.map(str::to_owned)).or(fallback)?)?;
    w.string(&name.unwrap_or_default())?;
    Some(w.0)
}

#[cfg(test)]
#[path = "text_menu_tests.rs"]
mod tests;
