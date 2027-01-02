use super::*;

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, count: usize) -> &'a [u8] {
        let (part, rest) = self.0.split_at(count);
        self.0 = rest;
        part
    }
    fn count(&mut self) -> usize { u32::from_le_bytes(self.take(4).try_into().unwrap()) as usize }
    fn range(&mut self) -> Option<(usize, usize)> { (self.count() == 2).then(|| (self.count(), self.count())) }
    fn string(&mut self) -> &'a str {
        let count = self.count();
        std::str::from_utf8(self.take(count)).unwrap()
    }
}

#[derive(Debug, PartialEq)]
struct Menu<'a> {
    range: Option<(usize, usize)>,
    attributed: Option<(usize, usize)>,
    selects: bool,
    text: &'a str,
    link: Option<&'a str>,
}

#[derive(Clone, Copy)]
struct Request<'a> {
    text: &'a str,
    anywhere: bool,
    selected: Option<(i64, i64)>,
    link: Option<(i64, i64)>,
    header: Option<&'a str>,
    word: Option<(i64, i64)>,
    selection_only: bool,
    paragraph: bool,
    disabled: bool,
    selectable: bool,
}

const TEXT: Request<'static> = Request {
    text: "Read the docs today", anywhere: true, selected: None, link: None, header: None, word: None,
    selection_only: false, paragraph: false, disabled: false, selectable: true,
};
const WORD: Option<(i64, i64)> = Some((0, 4));
const LINK: Option<(i64, i64)> = Some((9, 4));

fn open<T>(r: Request<'_>, check: impl FnOnce(Option<Menu<'_>>) -> T) -> T {
    let pair = |range: Option<(i64, i64)>| range.map(|(start, length)| [Input::Int(start), Input::Int(length)]);
    let (selected, link, word) = (pair(r.selected), pair(r.link), pair(r.word));
    fn value<'a>(pair: &'a Option<[Input<'a>; 2]>) -> Input<'a> { pair.as_ref().map_or(Input::Null, |pair| Input::List(pair)) }
    let target = [value(&link), r.header.map_or(Input::Null, Input::Text)];
    let has_link = r.link.is_some() || r.header.is_some();
    let answer = answer(&[
        Input::Text("textMenu"), Input::Text(r.text), Input::Bool(r.anywhere), value(&selected),
        if has_link { Input::List(&target) } else { Input::Null }, value(&word),
        Input::Bool(r.selection_only), Input::Bool(r.paragraph), Input::Bool(r.disabled), Input::Bool(r.selectable),
    ]).unwrap();
    let mut reader = Reader(answer.as_deref().unwrap_or_default());
    check(answer.is_some().then(|| {
        let (range, attributed) = (reader.range(), reader.range());
        let flags = reader.take(1)[0];
        let (text, link) = (reader.string(), reader.string());
        Menu { range, attributed, selects: flags & SELECTS != 0, text, link: (flags & NAMES_LINK != 0).then_some(link) }
    }))
}

fn text(r: Request<'_>) -> Option<String> { open(r, |menu| menu.map(|menu| menu.text.to_owned())) }
fn range(r: Request<'_>) -> Option<Option<(usize, usize)>> { open(r, |menu| menu.map(|menu| menu.range)) }

#[test]
fn the_selection_comes_before_the_link_and_the_word() {
    let all = Request { selected: Some((5, 8)), link: LINK, word: WORD, ..TEXT };
    open(all, |menu| {
        assert_eq!(menu, Some(Menu { range: Some((5, 8)), attributed: Some((5, 8)), selects: false, text: "the docs", link: Some("docs") }));
    });
    assert_eq!(text(Request { selected: None, ..all }).unwrap(), "docs");
    assert_eq!(text(Request { word: WORD, ..TEXT }).unwrap(), "Read");
    assert_eq!(text(Request { selected: Some((14, 5)), ..all }).unwrap(), "today");
}

#[test]
fn a_selection_outside_of_the_text_is_left_out() {
    for selected in [(i64::MAX, 0), (3, 0), (15, 9), (3, i64::MAX)] {
        let request = Request { selected: Some(selected), word: WORD, ..TEXT };
        assert_eq!(range(request), Some(Some((0, 4))));
        assert_eq!(range(Request { anywhere: false, ..request }), None);
    }
    assert_eq!(range(Request { word: Some((15, 9)), ..TEXT }), Some(None));
    assert_eq!(range(Request { link: Some((15, 9)), ..TEXT }), None);
}

#[test]
fn a_copied_range_cannot_split_a_surrogate_pair() {
    let copy = |selected| text(Request { text: "a🙂b", selected: Some(selected), ..TEXT });
    assert_eq!(copy((1, 2)).unwrap(), "🙂");
    assert_eq!(copy((1, 1)), None);
    assert_eq!(copy((2, 1)), None);
}

#[test]
fn selectable_text_needs_a_link_or_a_selection() {
    let text = Request { anywhere: false, ..TEXT };
    assert_eq!(range(Request { word: WORD, ..text }), None);
    assert_eq!(range(Request { link: LINK, ..text }), Some(Some((9, 4))));
    assert_eq!(range(Request { selected: WORD, ..text }), Some(Some((0, 4))));
}

#[test]
fn a_quote_header_is_the_text_of_its_link() {
    open(Request { header: Some("Source"), ..TEXT }, |menu| {
        assert_eq!(menu, Some(Menu { range: None, attributed: None, selects: false, text: "Source", link: Some("Source") }));
    });
}

#[test]
fn without_a_range_the_whole_text_is_meant() {
    let menu = |request| open(request, |menu| menu.map(|menu| (menu.text.to_owned(), menu.attributed, menu.link.is_some())));
    assert_eq!(menu(TEXT), Some((TEXT.text.to_owned(), Some((0, 19)), false)));
    assert_eq!(menu(Request { paragraph: true, ..TEXT }), Some((TEXT.text.to_owned(), None, false)));
    assert_eq!(menu(Request { selection_only: true, ..TEXT }), Some((String::new(), None, false)));
}

#[test]
fn a_disabled_text_of_a_paragraph_has_no_menu() {
    let disabled = Request { word: WORD, disabled: true, ..TEXT };
    assert_eq!(range(disabled), Some(Some((0, 4))));
    assert_eq!(range(Request { paragraph: true, ..disabled }), None);
    assert_eq!(range(Request { selection_only: true, ..disabled }), None);
}

#[test]
fn the_menu_selects_what_it_copies_in_a_selectable_text() {
    let selects = |request| open(request, |menu| menu.unwrap().selects);
    let word = Request { word: WORD, ..TEXT };
    assert!(selects(word));
    assert!(selects(Request { selected: Some((3, 0)), ..word }));
    assert!(!selects(Request { selected: Some((5, 8)), ..word }));
    assert!(!selects(Request { selectable: false, ..word }));
    assert!(!selects(TEXT));
}
