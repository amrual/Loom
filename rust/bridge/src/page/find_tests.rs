use super::*;
use crate::page::{self as bridge, Event, Output, PageHandle, SlotId, frame::Writer, host, motion_tests::test_document, with_page_snapshot};

#[derive(Clone)]
enum V {
    Null,
    Bool(bool),
    Int(i64),
    Double(f64),
    Text(String),
    List(Vec<V>),
    Raw(Vec<u8>),
}

use V::{Bool, Double, Int, List, Null};

fn word(text: &str) -> V {
    V::Text(text.to_owned())
}

impl V {
    fn write(&self, w: &mut Writer) {
        match self {
            Null => library::input(w, Input::Null).unwrap(),
            Bool(is_on) => library::input(w, Input::Bool(*is_on)).unwrap(),
            Int(n) => library::input(w, Input::Int(*n)).unwrap(),
            Double(n) => library::input(w, Input::Double(*n)).unwrap(),
            V::Text(text) => library::input(w, Input::Text(text)).unwrap(),
            List(items) => {
                w.byte(6).unwrap();
                w.count(items.len()).unwrap();
                items.iter().for_each(|item| item.write(w));
            }
            V::Raw(bytes) => w.put(bytes).unwrap(),
        }
    }

    fn with<R>(&self, work: impl FnOnce(Input<'_>) -> R) -> R {
        let mut w = Writer(b"LPI1".to_vec());
        self.write(&mut w);
        bridge::input::packet(&w.0, |input| Some(work(input))).unwrap()
    }
}

struct Reply(Vec<u8>, usize);

impl Reply {
    fn bytes(&mut self, count: usize) -> &[u8] {
        self.1 += count;
        &self.0[self.1 - count..self.1]
    }

    fn count(&mut self) -> usize {
        u32::from_le_bytes(self.bytes(4).try_into().unwrap()) as usize
    }

    fn number(&mut self) -> f64 {
        f64::from_le_bytes(self.bytes(8).try_into().unwrap())
    }

    fn string(&mut self) -> String {
        let count = self.count();
        String::from_utf8(self.bytes(count).to_vec()).unwrap()
    }

    fn rects(&mut self) -> Vec<[f64; 4]> {
        (0..self.count()).map(|_| std::array::from_fn(|_| self.number())).collect()
    }

    fn is_at_end(&self) -> bool {
        self.1 == self.0.len()
    }
}

struct TestPage(u64);

impl Drop for TestPage {
    fn drop(&mut self) {
        assert!(crate::free(self.0));
    }
}

#[derive(Debug, PartialEq)]
struct Told {
    status: u8,
    processed: usize,
    found: usize,
}

fn letters(text: &str, is_open: bool, covered: &[Range<usize>]) -> V {
    let units = 0..text.encode_utf16().count();
    let glyphs = units.filter(|unit| !covered.iter().any(|range| range.contains(unit))).flat_map(|unit| {
        [Int(unit as i64), Int(1), Double(unit as f64 * 10.), Double(0.), Double(10.), Double(20.), Int(0)]
    });
    List(vec![word(text), Bool(is_open), List(glyphs.collect())])
}

fn typed(text: &str) -> V {
    letters(text, false, &[])
}

impl TestPage {
    fn new(source: &str) -> Self {
        Self(host::tests::hosted_document(&test_document(source), 1))
    }

    fn answered_by(host: u64, source: &str) -> Self {
        Self(host::tests::hosted_document(&test_document(source), host))
    }

    fn live<R>(&self, work: impl FnOnce(&mut LivePage) -> R) -> R {
        let handle = crate::page::find::<PageHandle>(self.0).unwrap();
        let mut guard = handle.lock().unwrap();
        work(guard.as_mut().unwrap())
    }

    fn ask(&self, name: &str, args: &[V]) -> Option<Reply> {
        let mut request = vec![word(name)];
        request.extend_from_slice(args);
        let answer = List(request).with(|request| queries::query(self.0, list(request).unwrap()));
        answer.map(|bytes| Reply(bytes, 0))
    }

    fn set(&self, slot: u32, value: V) {
        value.with(|value| {
            self.live(|live| bridge::perform(live, live.surface, &[Event::Set(SlotId(slot), value)], &[], Output::Advance).unwrap())
        });
    }

    fn resize(&self, width: f64) {
        self.live(|live| {
            let surface = bridge::Surface { viewport: Size { width, height: 200. }, ..live.surface };
            bridge::perform(live, surface, &[], &[], Output::Advance).unwrap();
        });
    }

    fn list(&self) -> i64 {
        with_page_snapshot(self.0, |s| {
            s.session.instances().iter().find(|i| s.session.lazy_rows(i.identity).is_some()).unwrap().node.0.into()
        })
        .unwrap()
    }

    fn open(&self, query: &str, basis: V) -> Option<(i64, usize)> {
        let mut reply = self.ask("findOpen", &[Int(self.list()), word(query), basis, Bool(true)])?;
        Some((reply.count() as i64, reply.count()))
    }

    fn told(reply: &mut Reply) -> Told {
        let told = Told { status: reply.bytes(1)[0], processed: reply.count(), found: reply.count() };
        reply.count();
        told
    }

    fn rows(&self, id: i64, most: i64) -> Option<(Told, Vec<usize>)> {
        self.live(|live| live.find.read.clear());
        let mut reply = self.ask("findRows", &[Int(id), Int(most)])?;
        let told = Self::told(&mut reply);
        assert!(reply.is_at_end());
        Some((told, self.live(|live| live.find.read.iter().map(|&row| row as usize).collect())))
    }

    fn finish(&self, id: i64) -> (Told, Vec<usize>) {
        let mut read = Vec::new();
        loop {
            let (told, rows) = self.rows(id, 64).unwrap();
            read.extend(rows);
            if told.status != 0 {
                return (told, read);
            }
        }
    }

    fn shown(&self, hidden: &[&str], texts: &[V]) -> (i64, u8, Vec<(usize, String)>) {
        let leaves = self.ask("findTexts", &[List(hidden.iter().map(|name| word(name)).collect()), Bool(true)]).unwrap();
        assert_eq!(leaves.0.len(), texts.len() * 8);
        self.read(texts, 1000)
    }

    fn read(&self, texts: &[V], limit: i64) -> (i64, u8, Vec<(usize, String)>) {
        let mut reply = self.ask("findGlyphs", &[Null, Int(limit), List(texts.to_vec())]).unwrap();
        let (generation, omitted) = (reply.count() as i64, reply.bytes(1)[0]);
        let segments = (0..reply.count()).map(|_| (reply.count(), reply.string())).collect();
        (generation, omitted, segments)
    }

    fn matches(&self, generation: i64, query: &str) -> Vec<[usize; 3]> {
        let Some(mut reply) = self.ask("findMatches", &[Int(generation), word(query)]) else { return Vec::new() };
        let mut found = Vec::new();
        while !reply.is_at_end() {
            found.push(std::array::from_fn(|_| reply.count()));
        }
        found
    }

    fn marks(&self, generation: i64, matches: &[[usize; 3]], chosen: Option<[usize; 3]>) -> Option<Vec<(usize, Vec<[f64; 4]>, Vec<[f64; 4]>)>> {
        let ints = |place: [usize; 3]| place.map(|n| Int(n as i64)).to_vec();
        let matches = matches.iter().flat_map(|&place| ints(place)).collect();
        let mut reply = self.ask("findMarks", &[Int(generation), List(matches), chosen.map_or(Null, |place| List(ints(place)))])?;
        Some((0..reply.count()).map(|_| (reply.count(), reply.rects(), reply.rects())).collect())
    }
}

const WHOLE: Frame = Frame { x: -1000., y: -1000., width: 3000., height: 3000. };

fn glyph(start: usize, x: f64, width: f64, line: i64) -> Glyph {
    Glyph { units: start..start + 1, frame: Frame { x, y: line as f64 * 20., width, height: 15. }, line }
}

fn sides(frames: Vec<Frame>) -> Vec<[f64; 4]> {
    frames.into_iter().map(|f| [f.x, f.y, f.width, f.height]).collect()
}

const ROWS: &str = r#"
state items = range(0, 100)
state value = "old"
state unused = 0
state hidden = false
ScrollView { List(spacing: 0) {
    for i in items key i {
        VStack(alignment: .leading) { Text("row \(i) Needle \(value)").id("row_\(i)") }.frame(height: 32)
    }
}.padding(h: 12) }.id("scroll").hidden(hidden)
"#;

fn row(value: &'static str) -> impl Fn(usize) -> V {
    move |i| typed(&format!("row {i} Needle {value}"))
}

#[test]
fn glyphs_keep_their_visible_part() {
    let clip = Frame { x: 0., y: 0., width: 20., height: 20. };
    let at = |x, y, width| cut(Glyph { units: 3..4, frame: Frame { x, y, width, height: 10. }, line: 2 }, clip);
    let part = at(15., 4., 8.).unwrap();
    assert_eq!((part.units.clone(), part.line), (3..4, 2));
    assert_eq!(sides(vec![part.frame]), [[15., 4., 5., 10.]]);
    assert_eq!(at(20., 0., 8.), None);
    assert_eq!(sides(vec![at(5., 0., 0.).unwrap().frame]), [[5., 0., 0., 10.]]);
    assert_eq!(at(5., 16., 0.), None);
}

#[test]
fn a_text_splits_where_letters_are_hidden() {
    let string: Vec<u16> = "abcdefg".encode_utf16().collect();
    let found = pieces(&string, [0, 1, 2, 5, 6].map(|i| glyph(i, i as f64 * 10., 10., 0)).to_vec());
    let told: Vec<_> = found.iter().map(|piece| (piece.start, piece.string.as_str(), piece.glyphs.len())).collect();
    assert_eq!(told, [(0, "abc", 3), (5, "fg", 2)]);
    assert_eq!(sides(rects(&found[1], &(6..7))), [[60., 0., 10., 15.]]);
    let mixed = pieces(&string, vec![glyph(4, 0., 1., 1), glyph(1, 1., 1., 0), glyph(0, 0., 1., 0), glyph(3, 1., 1., 1)]);
    assert_eq!(mixed.iter().map(|piece| (piece.start, piece.length)).collect::<Vec<_>>(), [(0, 2), (3, 2)]);
    assert!(pieces(&string, Vec::new()).is_empty());
}

#[test]
fn rects_join_neighbours_on_one_line_only() {
    let string: Vec<u16> = "abcde".encode_utf16().collect();
    let places = [(0., 0), (10., 0), (30., 0), (0., 1), (10., 1)];
    let glyphs = places.iter().enumerate().map(|(i, &(x, line))| glyph(i, x, 10., line)).collect();
    let text = pieces(&string, glyphs).remove(0);
    assert_eq!(sides(rects(&text, &(0..5))), [[0., 0., 20., 15.], [30., 0., 10., 15.], [0., 20., 20., 15.]]);
    assert_eq!(sides(rects(&text, &(1..2))), [[10., 0., 10., 15.]]);
    assert!(rects(&text, &(1..1)).is_empty());
    let backwards = pieces(&string, [2, 1, 0].map(|i| glyph(i, (2 - i) as f64 * 10., 10., 0)).to_vec()).remove(0);
    assert_eq!(sides(rects(&backwards, &(0..2))), [[10., 0., 20., 15.]]);
    let unseen = pieces(&string, vec![glyph(0, 0., 0., 0), glyph(1, 0., 10., 0)]).remove(0);
    assert_eq!(sides(rects(&unseen, &(0..2))), [[0., 0., 10., 15.]]);
}

#[test]
fn letters_are_found_in_every_order_of_their_clusters() {
    let ranges = [3..6, 3..6, 5..7, 7..8, 4..5, 4..9];
    let string: Vec<u16> = "abcdefghi".encode_utf16().collect();
    let orders: [&[usize]; 9] = [&[0, 1, 2, 3], &[3, 2, 1, 0], &[0, 2, 1, 3], &[0, 4, 2, 3], &[0, 2, 5], &[0, 3, 2], &[3, 0], &[1], &[]];
    for order in orders {
        let glyphs: Vec<_> = order.iter().enumerate().map(|(at, &id)| {
            let frame = Frame { x: at as f64 * 2., y: 0., width: if id == 1 { 0. } else { 1. }, height: 1. };
            Glyph { units: ranges[id].clone(), frame, line: 0 }
        }).collect();
        let found = pieces(&string, glyphs.clone());
        let covered = |unit: &usize| glyphs.iter().any(|glyph| glyph.units.contains(unit));
        let starts: Vec<_> = (0..9).filter(|unit| covered(unit) && (*unit == 0 || !covered(&(unit - 1)))).collect();
        assert_eq!(found.iter().map(|piece| piece.start).collect::<Vec<_>>(), starts);
        assert_eq!(found.iter().map(|piece| piece.length).sum::<usize>(), (0..9).filter(covered).count());
        for start in 0..=9 {
            for length in 0..=4 {
                let meets = |glyph: &&Glyph| glyph.units.start < start + length && glyph.units.end > start && length > 0 && glyph.frame.width > 0.;
                let expected: Vec<_> = glyphs.iter().filter(meets).map(|glyph| glyph.frame).collect();
                let told: Vec<_> = found.iter().flat_map(|piece| rects(piece, &(start..start + length))).collect();
                assert_eq!(sides(told).len(), expected.len(), "{order:?} {start} {length}");
            }
        }
    }
}

#[test]
fn painted_letters_are_read_once_while_their_place_stays() {
    let mut seen = finder::Seen { request: Vec::new(), answer: None, clip: WHOLE, room: 9, reading: None, found: Vec::new() };
    let units = "one two".encode_utf16().collect::<Vec<_>>();
    let glyph = |at: usize| Glyph { units: at..at + 1, frame: Frame { x: at as f64, y: 0., width: 1., height: 9. }, line: 0 };
    let mut count = 0;
    let mut read = |clip, room: usize| {
        let letters = || {
            count += 1;
            let cost = room.min(7);
            Some(Reading { pieces: pieces(&units, (0..cost).map(glyph).collect()), cost, omitted: if cost < 7 { LIMIT } else { 0 }, is_open: false })
        };
        seen.read(clip, room, "two", letters).unwrap();
        (count, seen.found.iter().flatten().map(|(range, _)| range.clone()).collect::<Vec<_>>())
    };
    assert_eq!([read(WHOLE, 9), read(WHOLE, 7)], [(1, vec![4..7]), (1, vec![4..7])]);
    let cut = Frame { x: 1., ..WHOLE };
    assert_eq!([9, 6, 6, 7].map(|room| read(cut, room)), [(2, vec![4..7]), (3, Vec::new()), (3, Vec::new()), (4, vec![4..7])]);
}

#[test]
fn letters_without_ink_and_pictures_are_not_read() {
    let read = |glyphs: Vec<[f64; 7]>, room| {
        let numbers = glyphs.into_iter().flatten().enumerate().map(|(i, n)| if [0, 1, 6].contains(&(i % 7)) { Int(n as i64) } else { Double(n) });
        let answer = List(vec![word("a\u{fffc}bc"), Bool(true), List(numbers.collect())]);
        answer.with(|answer| reading(answer, WHOLE, room))
    };
    let plain = |start, length| [start, length, start * 10., 0., 10., 20., 0.];
    let ranges = |glyphs| read(glyphs, 9).unwrap().pieces.iter().map(|piece| piece.start..piece.start + piece.length).collect::<Vec<_>>();
    assert_eq!(ranges(vec![plain(0., 1.), plain(1., 1.), plain(2., 1.)]), [0..1, 2..3]);
    assert!(ranges(vec![plain(0., 2.), plain(2., 0.), plain(3., 2.)]).is_empty());
    assert!(ranges(vec![[0., 1., f64::INFINITY, 0., 10., 20., 0.], [0., 1., 0., 0., 10., 0., 0.]]).is_empty());
    assert!(read(vec![plain(-1., 1.)], 9).is_none());
    let full = read(vec![plain(0., 1.), plain(2., 1.), plain(3., 1.)], 2).unwrap();
    assert_eq!((full.cost, full.omitted, full.pieces.len(), full.is_open), (2, LIMIT, 2, true));
    let whole = read(vec![plain(0., 1.), plain(2., 1.)], 2).unwrap();
    assert_eq!((whole.cost, whole.omitted), (2, 0));
    assert_eq!(Int(2).with(|answer| reading(answer, WHOLE, 9)).unwrap().omitted, UNSUPPORTED);
    assert!(Null.with(|answer| reading(answer, WHOLE, 9)).is_none());
}

#[test]
fn a_search_reads_rows_that_were_never_built() {
    let page = TestPage::new(ROWS);
    let built = || with_page_snapshot(page.0, |s| (s.revision, s.session.instances().iter().map(|i| i.identity).collect::<Vec<_>>())).unwrap();
    let before = built();
    let (id, count) = page.open("needle", Null).unwrap();
    assert_eq!(count, 100);
    assert_eq!(page.finish(id), (Told { status: 1, processed: 100, found: 100 }, (0..100).collect()));
    assert_eq!(built(), before);
    let mut target = page.ask("findTarget", &[Int(id), Int(99)]).unwrap();
    assert!(target.count() < 100 && target.bytes(1) == [0] && target.number() > 2000.);
    assert!(page.ask("findTarget", &[Int(id), Int(100)]).is_none());
    assert!(page.ask("findEnd", &[Int(id)]).is_some());
    assert!(page.rows(id, 0).is_none());
}

#[test]
fn a_batch_has_at_most_sixty_four_rows_and_an_empty_query_none() {
    let page = TestPage::new(ROWS);
    let (id, _) = page.open("needle", Null).unwrap();
    let read: usize = page.rows(id, 500).unwrap().1.len();
    assert!((1..=64).contains(&read), "{read}");
    let (empty, _) = page.open("", Null).unwrap();
    assert_eq!(page.rows(empty, 8).unwrap(), (Told { status: 1, processed: 0, found: 0 }, Vec::new()));
    let none = TestPage::new(&ROWS.replace("range(0, 100)", "[]"));
    let (id, count) = none.open("needle", Null).unwrap();
    assert_eq!((count, none.rows(id, 8).unwrap().0), (0, Told { status: 1, processed: 0, found: 0 }));
}

#[test]
fn a_search_holds_until_something_its_rows_depend_on_changes() {
    let holds = |change: &dyn Fn(&TestPage)| {
        let page = TestPage::new(ROWS);
        let (id, _) = page.open("needle", Null).unwrap();
        assert!(page.rows(id, 0).is_some());
        change(&page);
        page.rows(id, 0).is_some()
    };
    assert!(holds(&|page| page.set(2, Int(5))));
    assert!(holds(&|page| page.set(1, word("old"))));
    assert!(!holds(&|page| page.set(1, word("new"))));
    assert!(holds(&|page| {
        page.set(1, word("new"));
        page.set(1, word("old"));
    }));
    assert!(!holds(&|page| page.set(0, List((0..90).map(Int).collect()))));
    assert!(!holds(&|page| page.resize(220.)));
    assert!(!holds(&|page| page.set(3, Bool(true))));
    assert!(!holds(&|page| {
        let list = with_page_snapshot(page.0, |s| s.session.instances().iter().find(|i| s.session.lazy_rows(i.identity).is_some()).unwrap().identity.0).unwrap();
        assert_eq!(page.ask("moveDisplayRow", &[Int(list as i64), Int(0), Int(5)]).unwrap().0, [1]);
    }));
}

#[test]
fn a_search_ends_when_another_alternative_is_shown() {
    let page = TestPage::new(r#"ViewThatFits {
        ScrollView { List { for row in [1, 2, 3, 4] key row { Text("\(row)") } } }.frame(width: 150)
        Text("chosen")
    }"#);
    let (id, _) = page.open("1", Null).unwrap();
    assert!(page.rows(id, 0).is_some());
    page.resize(100.);
    assert!(page.rows(id, 0).is_none());
    assert!(page.open("1", Null).is_none());
}

#[test]
fn rows_are_as_wide_as_their_list_without_its_padding() {
    let page = TestPage::new(ROWS);
    page.resize(200.);
    let (id, _) = page.open("needle", Null).unwrap();
    assert_eq!(page.live(|live| live.find.searches.iter().find(|search| i64::from(search.id) == id).unwrap().scope.width), 176.);
}

#[test]
fn only_a_visible_plain_list_can_be_searched() {
    let rows = r#"List { for row in [1, 2, 3, 4] key row { Text("\(row)") } }"#;
    let can = |source: &str| TestPage::new(&format!("state seen = 1\n{}", source.replace("ROWS", rows))).open("1", Null).is_some();
    for source in [
        "ScrollView { ROWS }",
        r#"VStack { Text("title"); ScrollView { ROWS }.clip().opacity(0.4) }.background(.accent).cornerRadius(8)"#,
        "VStack { ScrollView { ROWS } }.clip()",
    ] {
        assert!(can(source), "{source}");
    }
    for change in [".hidden(true)", ".opacity(0)", ".scale(1.5)", ".scale(x: 2, y: 1)", ".scale(x: 1, y: 2)", ".rotation(30)", ".blur(4)"] {
        assert!(!can(&format!("VStack {{ ScrollView {{ ROWS }} }}{change}")), "{change}");
    }
    for source in [
        r#"ScrollView(.horizontal) { HList { for row in [1, 2] key row { Text("\(row)") } } }"#,
        r#"ScrollView { LazyGrid(columns: 2) { for row in [1, 2] key row { Text("\(row)") } } }"#,
        r#"ViewThatFits { ScrollView { ROWS }.frame(width: 1000); Text("chosen") }"#,
        "Pager(selection: $seen) { ScrollView { ROWS }; ScrollView { ROWS } }",
    ] {
        assert!(!can(source), "{source}");
    }
}

#[test]
fn a_row_is_read_only_when_every_view_in_it_can_be_read() {
    let status = |row: &str| {
        let page = TestPage::new(&format!("ScrollView {{ List {{ for i in [1] key i {{ {row} }} }} }}"));
        let (id, _) = page.open("x", Null).unwrap();
        page.finish(id).0.status
    };
    for row in [
        r#"HStack { Image("a").frame(width: 20, height: 20)  VStack { Text("name")  Text("message") } }"#,
        r#"VStack { ScrollView(.horizontal) { Text("wide") } }"#,
        r#"VStack { HStack { Text("name") }.opacity(0.5) }"#,
        r#"HStack { Rect().frame(width: 10, height: 10).rotation(90) Rect().frame(width: 10, height: 10).blur(4) Text("name") }"#,
    ] {
        assert_eq!(status(row), 1, "{row}");
    }
    for row in [
        r#"HStack { Image("a")  VStack { Text("name") } }"#,
        r#"VStack { Text("name")  HStack { Spinner() } }"#,
        r#"VStack { Text("name").secretText("x") }"#,
        r#"VStack { Text("name").aboveNatives() }"#,
        r#"VStack { Text("name").blur(4) }"#,
        r#"VStack { Text("name").scale(2) }"#,
    ] {
        assert_eq!(status(row), 2, "{row}");
    }
    let many = |count: usize| status(&format!(r#"VStack {{ for n in range({count}) key n {{ Text("x") }} }}"#));
    assert_eq!((many(900), many(2100)), (1, 2));
}

#[test]
fn a_row_with_words_that_the_search_does_not_know_is_left_out() {
    let source = r#"ScrollView { List { for i in range(0, 100) key i {
        if i == 97 { Text(l10n("title")) } else { if i == 98 { Text(l10n("title", i)) } else { Text("row \(i)") } }
    } } }"#;
    let page = TestPage::new(source);
    let (id, _) = page.open("row", Null).unwrap();
    let (told, read) = page.finish(id);
    assert_eq!(told, Told { status: 2, processed: 100, found: 98 });
    assert_eq!(read, (0..97).chain([99]).collect::<Vec<_>>());
}

#[test]
fn the_next_query_reads_only_the_rows_that_are_missing() {
    let page = TestPage::new(ROWS);
    let basis = || List(vec![Int(7), word("en")]);
    let (first, _) = page.open("n", basis()).unwrap();
    for i in 0..10 {
        assert_eq!(page.rows(first, 1).unwrap().1, [i]);
    }
    page.ask("findEnd", &[Int(first)]).unwrap();
    let read = |query: &str, basis: V| {
        let (id, _) = page.open(query, basis).unwrap();
        let (told, read) = page.finish(id);
        (told.status, told.found, read.len())
    };
    assert_eq!(read("needle", basis()), (1, 100, 90));
    assert_eq!(read("row 7", basis()), (1, 11, 0));
    let (all, _) = page.open("n", basis()).unwrap();
    let started = Instant::now();
    let (told, again) = page.rows(all, 500).unwrap();
    assert!(told.processed == 64 || (1..64).contains(&told.processed) && started.elapsed() >= BATCH, "{told:?}");
    assert_eq!((told.status, told.found, again), (0, told.processed, Vec::new()));
    assert_eq!(read("row 7", Null), (1, 11, 100));
    assert_eq!(read("row 7", basis()), (1, 11, 0));
    page.set(2, Int(1));
    page.set(1, word("old"));
    assert_eq!(read("row 7", basis()).2, 0);
    assert_eq!(read("row 7", List(vec![Int(8), word("en")])).2, 100);
    assert_eq!(read("row 7", basis()).2, 100);
    page.resize(300.);
    assert_eq!(read("row 7", basis()).2, 100);
    page.ask("findEnd", &[Null]).unwrap();
    assert_eq!(read("row 7", basis()).2, 100);
    page.set(1, word("new"));
    assert_eq!(read("row 7", basis()).2, 100);
}

#[test]
fn a_row_that_asked_for_a_word_is_read_again() {
    let page = TestPage::answered_by(17, r#"ScrollView { List { for i in range(0, 100) key i { if i == 97 { Text(l10n("title")) } else { Text("row") } } } }"#);
    let read = || {
        let (id, _) = page.open("word", Int(1)).unwrap();
        let (told, read) = page.finish(id);
        assert_eq!((told.status, told.found), (1, 1));
        read
    };
    assert_eq!((read().len(), read()), (100, vec![97]));
}

#[test]
fn rows_that_ask_the_app_are_read_again_after_every_step_of_the_page() {
    let page = TestPage::answered_by(3, r#"import time
        ScrollView { List { for i in range(0, 100) key i { if i == 97 { Text("\(time.media())") } else { Text("row") } } } }"#);
    let read = || {
        let (id, _) = page.open("row", Int(1)).unwrap();
        let (told, read) = page.finish(id);
        assert_eq!((told.status, told.found), (1, 99));
        read.len()
    };
    assert_eq!([read(), read()], [100, 0]);
    page.live(|live| bridge::perform(live, live.surface, &[Event::Refresh], &[], Output::Advance).unwrap());
    assert_eq!([read(), read()], [100, 0]);
}

#[test]
fn kept_rows_have_a_limit() {
    let row = |length, is_whole| Row {
        key: Vec::new(),
        texts: vec![RowText { path: Vec::new(), pieces: vec![Piece { start: 0, string: String::new(), length, glyphs: Vec::new() }] }],
        limited: Vec::new(),
        cost: length,
        is_whole,
    };
    let half = KEPT_BYTES / 2 - 128;
    let mut kept = Kept::default();
    kept.keep(0, &row(half, true));
    assert!(kept.row(0, half).is_some() && kept.row(0, half - 1).is_none());
    kept.keep(1, &row(half + 1, true));
    assert!(kept.row(1, half * 2).is_none());
    kept.keep(1, &row(half, true));
    assert!(kept.row(1, half).is_some());
    kept.keep(2, &row(0, true));
    assert!(kept.row(2, half).is_none());
    kept.keep(1, &row(10, false));
    assert!(kept.row(1, half).is_none());
    kept.keep(1, &row(half, true));
    assert!(kept.row(1, half).is_some());
    kept.begin(b"other");
    assert!(kept.row(0, half).is_none() && kept.bytes == 0);
}

fn search(count: u32, glyphs: usize, found: usize) -> Search {
    let place = |id| Found { id: id as u32, row: 0, spot: Spot { list: InstanceId(0), key: Vec::new(), path: Vec::new() }, units: 0..1, string: String::new() };
    Search {
        open: Vec::new(),
        read: 0,
        kept: None,
        id: 1,
        node: 0,
        query: "aa".into(),
        scope: Scope { list: InstanceId(1), count, width: 10., order: None, inputs: Vec::new() },
        values: Vec::new(),
        basis: None,
        has_trees: true,
        status: Status::Searching,
        processed: 0,
        glyphs,
        omitted: false,
        found: (0..found).map(place).collect(),
        pending: Vec::new(),
        next: found as u32,
    }
}

fn kept_row(text: &str, cost: usize, is_whole: bool) -> Option<Row> {
    let texts = vec![RowText { path: vec![2], pieces: shown_pieces(text, &[]) }];
    Some(Row { key: vec![1], texts, limited: Vec::new(), cost, is_whole })
}

#[test]
fn the_glyph_and_match_limits_end_a_search_early() {
    let run = |mut search: Search, rows: Vec<Option<Row>>| {
        for row in rows {
            if !search.take(row.as_ref()) {
                break;
            }
        }
        (search.status as u8, search.processed, search.found.len())
    };
    let rows = |costs: [usize; 3]| costs.map(|cost| kept_row("xaaAA", cost, true)).into_iter().collect::<Vec<_>>();
    let pair = || vec![kept_row("aa", 2, true), kept_row("aa", 2, true)];
    assert_eq!(run(search(2, 4, 0), pair()), (1, 2, 2));
    assert_eq!(run(search(2, 3, 0), pair()), (2, 2, 1));
    assert_eq!(run(search(3, 3, 0), pair()), (2, 2, 1));
    assert_eq!(run(search(3, 10, 0), rows([5, 5, 0])), (2, 3, 4));
    assert_eq!(run(search(3, 11, 0), rows([5, 5, 0])), (1, 3, 6));
    assert_eq!(run(search(4, 11, 0), rows([5, 5, 0])), (0, 3, 6));
    assert_eq!(run(search(3, 100, 0), vec![kept_row("aa", 2, true), None, kept_row("aa", 2, true)]), (2, 3, 2));
    assert_eq!(run(search(1, 100, 0), vec![kept_row("aa", 2, false)]), (2, 1, 1));
    assert_eq!(run(search(3, 100, MOST_MATCHES - 1), rows([1, 1, 1])), (2, 2, MOST_MATCHES));
}

#[test]
fn a_place_is_found_again_in_the_next_search() {
    let page = TestPage::new(ROWS);
    let place = |id, index| V::Raw(page.ask("findPlace", &[Int(id), Int(index)]).unwrap().0);
    let (first, _) = page.open("needle", Null).unwrap();
    page.finish(first);
    let (kept, last) = (place(first, 41), place(first, 99));
    page.set(0, List((3..90).map(Int).collect()));
    assert!(page.rows(first, 0).is_none());
    let (next, _) = page.open("NEEDLE", Null).unwrap();
    page.finish(next);
    let at = |place: V| page.ask("findPlace", &[Int(next), place]).map(|mut reply| reply.count());
    assert_eq!(at(kept), Some(38));
    assert_eq!(at(last), None);
    let (other, _) = page.open("old", Null).unwrap();
    page.finish(other);
    assert_eq!(page.ask("findPlace", &[Int(next), place(other, 38)]).map(|mut reply| reply.count()), None);
}

#[test]
fn a_match_leads_to_the_same_text_on_the_screen() {
    let page = TestPage::new(r#"ScrollView { List(spacing: 0) { for i in range(0, 40) key i {
        VStack(alignment: .leading, spacing: 0) {
            Text("title \(i)")
            ScrollView(.horizontal) { HStack { for j in range(0, 3) key j { Text("cell \(i) \(j)") } } }.frame(width: 200, height: 30)
        }
    } } }"#);
    let texts = |i: usize| [format!("title {i}"), format!("cell {i} 0"), format!("cell {i} 1"), format!("cell {i} 2")];
    let (id, _) = page.open("cell", Null).unwrap();
    page.finish(id);
    let mounted = page.ask("findTexts", &[List(Vec::new()), Bool(true)]).unwrap().0.len() / 8;
    let answers: Vec<_> = (0..mounted / 4).flat_map(|i| texts(i).map(|text| typed(&text))).collect();
    let (generation, _, segments) = page.read(&answers, 100_000);
    let shown = |index| page.ask("findShown", &[Int(id), Int(index), Int(generation)]).map(|mut reply| (!reply.0.is_empty()).then(|| [reply.count(), reply.count(), reply.count()]));
    for index in [0, 2, 4] {
        let [segment, start, length] = shown(index).unwrap().unwrap();
        let row = index as usize / 3;
        assert_eq!(segments[segment].1, texts(row)[1 + index as usize % 3]);
        assert_eq!((start, length), (0, 4));
    }
    assert_eq!(shown(119), Some(None));
    assert_eq!(shown(120), None);
    assert!(page.ask("findShown", &[Int(id), Int(0), Int(generation - 1)]).is_none());
}

#[test]
fn equal_rows_of_two_lists_keep_their_matches_apart() {
    let list = r#"ScrollView { List { for i in range(0, 1) key i { Text("needle") } } }.frame(height: 60)"#;
    let page = TestPage::new(&format!("VStack {{ {list} {list} }}"));
    let lists: Vec<i64> = with_page_snapshot(page.0, |s| {
        s.session.instances().iter().filter(|i| s.session.lazy_rows(i.identity).is_some()).map(|i| i.node.0.into()).collect()
    })
    .unwrap();
    assert_eq!(lists.len(), 2);
    let ids: Vec<i64> = lists.iter().map(|&node| {
        let mut reply = page.ask("findOpen", &[Int(node), word("needle"), Null, Bool(true)]).unwrap();
        reply.count() as i64
    }).collect();
    for &id in &ids {
        page.finish(id);
    }
    let (generation, _, segments) = page.shown(&[], &[typed("needle"), typed("needle")]);
    assert_eq!(segments.len(), 2);
    let found: Vec<_> = ids.iter().map(|&id| page.ask("findShown", &[Int(id), Int(0), Int(generation)]).unwrap().count()).collect();
    assert_eq!(found, [0, 1]);
}

#[test]
fn a_search_keeps_the_row_it_was_told_to_keep() {
    let page = TestPage::new(ROWS);
    let scroll = with_page_snapshot(page.0, |s| s.session.instances().iter().position(|i| i.kind == Kind::Scroll as u8).unwrap()).unwrap() as u32;
    let move_by = |distance| page.live(|live| bridge::perform(live, live.surface, &[], &[bridge::Scroll { instance: scroll, distance }], Output::Advance).unwrap());
    let is_built = |row| with_page_snapshot(page.0, |s| s.session.instances().iter().any(|i| i.row_index == Some(row))).unwrap();
    assert!(is_built(0));
    let mut reply = page.ask("findOpen", &[Int(page.list()), word("needle"), Null, Bool(true), Int(0)]).unwrap();
    let id = reply.count() as i64;
    move_by(2000.);
    assert!(is_built(0), "the kept row was let go");
    page.ask("findEnd", &[Int(id)]).unwrap();
    move_by(10.);
    assert!(!is_built(0), "the row is still kept after the search ended");
}

#[test]
fn a_changed_text_no_longer_holds_its_match() {
    let page = TestPage::new(ROWS);
    let (id, _) = page.open("needle", Null).unwrap();
    page.finish(id);
    let mounted = page.ask("findTexts", &[List(Vec::new()), Bool(true)]).unwrap().0.len() / 8;
    let shown = |text: &str| {
        let answers: Vec<_> = (0..mounted).map(|_| typed(text)).collect();
        let (generation, ..) = page.read(&answers, 10_000);
        !page.ask("findShown", &[Int(id), Int(0), Int(generation)]).unwrap().0.is_empty()
    };
    assert!(shown("row 0 Needle old"));
    assert!(!shown("row 0 needle old"));
    assert!(!shown("row 0 Need"));
    assert!(!shown(""));
}

#[test]
fn secrets_and_hidden_texts_are_not_read() {
    let page = TestPage::new(r#"VStack(alignment: .leading) {
        Text("needle shown").id("shown")
        Text("needle hidden").hidden(true)
        Text("needle clear").opacity(0)
        Text("").secretText("needle")
        VStack(alignment: .leading) { Text("cut needle") }.frame(width: 30, height: 20).clip()
        Text("turned").rotation(20)
    }"#);
    let texts = [typed("needle shown"), typed("cut needle")];
    let (_, omitted, segments) = page.shown(&[], &texts);
    assert_eq!((omitted, segments), (UNSUPPORTED, vec![(0, "needle shown".into()), (0, "cut".into())]));
    assert_eq!(page.shown(&["shown"], &texts[1..]).2, [(0, "cut".into())]);
    let plain = TestPage::new(r#"VStack { Text("a") }"#);
    assert_eq!(plain.shown(&[], &[typed("a")]).1, 0);
    assert_eq!(plain.shown(&["other"], &[Int(1)]).1, UNREALIZED);
    let lazy = TestPage::new(ROWS);
    let mounted = lazy.ask("findTexts", &[List(Vec::new()), Bool(true)]).unwrap().0.len() / 8;
    assert_eq!(lazy.read(&vec![typed("a"); mounted], 1000).1, UNREALIZED);
    assert_eq!(lazy.read(&vec![typed("ab"); mounted], 3), (1, UNREALIZED | LIMIT, vec![(0, "ab".into()), (0, "a".into())]));
}

#[test]
fn what_nobody_sees_is_neither_read_nor_missed() {
    let texts = |source: &str| {
        let page = TestPage::new(source);
        let count = page.ask("findTexts", &[List(Vec::new()), Bool(true)]).unwrap().0.len() / 8;
        (count, page.read(&vec![typed("a"); count], 100).1)
    };
    let list = r#"ScrollView { List { for i in range(0, 100) key i { Text("row \(i)") } } }.frame(height: 100)"#;
    assert_eq!(texts(&format!(r#"VStack {{ Text("a") {list}.opacity(0) }}"#)), (1, 0));
    assert_eq!(texts(&format!(r#"VStack {{ Text("a") {list}.hidden(true) }}"#)), (1, 0));
    assert_eq!(texts(r#"ViewThatFits { VStack { Text("a") Text("b") }.frame(width: 5000) Text("chosen") }"#), (1, 0));
}

#[test]
fn a_match_in_a_strip_is_found_after_the_strip_was_scrolled() {
    let page = TestPage::new(r#"ScrollView { List(spacing: 0) { for i in range(0, 3) key i {
        ScrollView(.horizontal) { HList(spacing: 0) { for j in range(0, 60) key j { Text("cell \(j)").frame(width: 50, height: 30) } } }.frame(width: 200, height: 30)
    } } }"#);
    let cells: Vec<_> = (0..60).map(|j| typed(&format!("cell {j}"))).collect();
    let (id, _) = page.open("cell", Null).unwrap();
    let _ = cells;
    page.finish(id);
    let scroll = with_page_snapshot(page.0, |s| s.session.instances().iter().position(|i| i.kind == Kind::HScroll as u8).unwrap()).unwrap() as u32;
    page.live(|live| bridge::perform(live, live.surface, &[], &[bridge::Scroll { instance: scroll, distance: 2000. }], Output::Advance).unwrap());
    page.ask("findTexts", &[List(Vec::new()), Bool(true)]).unwrap();
    let shown = with_page_snapshot(page.0, |s| {
        let items = s.session.instances();
        let texts = items.iter().filter(|item| item.kind == Kind::Text as u8);
        texts.map(|item| items[item.parent.unwrap() as usize].row_index.or(item.row_index).unwrap()).collect::<Vec<_>>()
    })
    .unwrap();
    assert!(shown[0] > 0, "{shown:?}");
    let answers: Vec<_> = shown.iter().map(|j| typed(&format!("cell {j}"))).collect();
    let (generation, _, segments) = page.read(&answers, 10_000);
    let mut found = page.ask("findShown", &[Int(id), Int(shown[0].into()), Int(generation)]).unwrap();
    assert_eq!(segments[found.count()].1, format!("cell {}", shown[0]));
}

#[test]
fn a_moved_text_is_found_where_it_is_drawn() {
    let segments = |source: &str| {
        let page = TestPage::new(source);
        let count = page.ask("findTexts", &[List(Vec::new()), Bool(true)]).unwrap().0.len() / 8;
        page.read(&vec![typed("needle"); count], 100)
    };
    let cut = segments(r#"VStack(alignment: .leading) { VStack(alignment: .leading) { Text("needle").offset(y: 40) }.frame(height: 20).clip() }"#);
    assert_eq!((cut.1, cut.2.len()), (0, 0));
    let moved = segments(r#"VStack(alignment: .leading) { VStack(alignment: .leading) { Text("needle").offset(y: 10) }.offset(x: 5, y: 30).frame(height: 40).clip() }"#);
    assert_eq!((moved.1, moved.2), (0, vec![(0, "need".into())]));
    let aside = segments(r#"VStack(alignment: .leading) { VStack(alignment: .leading) { Text("needle").offset(x: -20) }.frame(height: 40).clip() }"#);
    assert_eq!(aside.2, [(2, "edle".into())]);
}

#[test]
fn a_text_that_a_path_moved_is_found_where_it_is_drawn() {
    let page = TestPage::new(r#"ZStack(alignment: .topLeading) {
        ScrollView { Rect().frame(height: 2000).fillWidth() }.fillWidth().fillHeight()
        VStack { Text("moved").offset(y: 90).scrollPath(offset: 0, at: [0, 100], y: [90, 10]) }
        Text("faded").scrollPath(offset: 0, at: [0, 100], opacity: [0, 1]).opacity(0)
        Text("shrunk").scrollPath(offset: 0, at: [0, 100], scale: [1, 0.5])
    }.fillWidth().fillHeight()"#);
    let scroll = with_page_snapshot(page.0, |s| s.session.instances().iter().position(|i| i.kind == Kind::Scroll as u8).unwrap()).unwrap() as u32;
    let origins = || {
        let count = page.ask("findTexts", &[List(Vec::new()), Bool(true)]).unwrap().0.len() / 8;
        let omitted = page.read(&vec![typed("a"); count], 100).1;
        page.live(|live| {
            let snapshot = live.page.snapshot().unwrap();
            let text = snapshot.session.instances().iter().position(|i| i.kind == Kind::Text as u8).unwrap();
            (count, omitted, snapshot.layout.found_origin(snapshot.layout.element(text).unwrap(), true)[1])
        })
    };
    let before = origins();
    assert_eq!((before.0, before.1), (2, 0));
    page.live(|live| bridge::perform(live, live.surface, &[], &[bridge::Scroll { instance: scroll, distance: 100. }], Output::Advance).unwrap());
    let after = origins();
    assert_eq!((after.0, after.1), (2, UNSUPPORTED));
    assert_eq!(before.2 - after.2, 80.);
}

#[test]
fn matches_ignore_case_and_do_not_overlap() {
    let page = TestPage::new(r#"VStack { Text("a") Text("b") Text("c") }"#);
    let (generation, _, segments) = page.shown(&[], &[typed("Aa aA"), letters("xx😀AaAxxxxaaAA", false, &[0..2, 7..11]), typed("🙂 ПРИВЕТ привет")]);
    assert_eq!(segments[1..3], [(2, "😀AaA".into()), (11, "aaAA".into())]);
    assert_eq!(page.matches(generation, "aa"), [[0, 0, 2], [0, 3, 2], [1, 2, 2], [2, 0, 2], [2, 2, 2]]);
    assert_eq!(page.matches(generation, "привет"), [[3, 3, 6], [3, 10, 6]]);
    assert!(page.matches(generation, "").is_empty());
    assert!(page.matches(generation + 1, "aa").is_empty());
}

#[test]
fn article_search_counts_case_variants_in_unmounted_rows() {
    let source = r#"
ScrollView { List(spacing: 0) { for i in range(0, 40) key i {
    Text("ϑ θ ϖ π ſ ᾀ ı ẞ").frame(height: 32)
} } }
"#;
    let opened = bridge::open_hosted(Some(&test_document(source)), 2, Some(&host::tests::opening()), host::Asker::new(1, host::tests::native));
    let page = TestPage(opened.id);
    for (query, count) in [("i", 0), ("ss", 40), ("θ", 80), ("ϑ", 80), ("Π", 80), ("s", 40), ("ἈΙ", 40), ("θ", 80)] {
        page.ask("findText", &[word(query), List(Vec::new()), Bool(false)]).unwrap();
        loop {
            let mut answer = page.ask("findNext", &[Int(4)]).unwrap();
            let status = answer.bytes(1)[0];
            if status != 0 {
                assert_eq!((status, answer.count()), (1, count), "{query}");
                break;
            }
        }
    }
}

#[test]
fn literal_matches_keep_utf16_offsets_and_do_not_join_texts() {
    let (one, two) = ("A😀café .*[x] 😀", "CAFÉ");
    let page = TestPage::new(&format!(r#"VStack(alignment: .leading) {{
        Text("{one}").selectable().id("one")
        Text("{two}").selectable().id("two")
    }}"#));
    let (generation, omitted, segments) = page.shown(&[], &[typed(one), typed(two)]);
    assert_eq!(omitted, 0);
    assert_eq!(segments, [(0, one.into()), (0, two.into())]);
    assert_eq!(page.matches(generation, "😀"), [[0, 1, 2], [0, 14, 2]]);
    assert_eq!(page.matches(generation, "café"), [[0, 3, 4], [1, 0, 4]]);
    assert_eq!(page.matches(generation, ".*[x]"), [[0, 8, 5]]);
    assert!(page.matches(generation, "x] 😀CAFÉ").is_empty());
    assert!(page.matches(generation, "").is_empty());
}

#[test]
fn a_replacement_character_separates_matches_without_renumbering_the_source() {
    let (one, two) = ("left\u{fffc}right", "office café e\u{301} 😀");
    let page = TestPage::new(&format!(r#"VStack(alignment: .leading) {{
        Text("{one}").selectable()
        Text("{two}").selectable()
    }}"#));
    let (generation, omitted, segments) = page.shown(&[], &[typed(one), typed(two)]);
    assert_eq!(omitted, 0);
    assert_eq!(segments, [(0, "left".into()), (5, "right".into()), (0, two.into())]);
    assert!(page.matches(generation, "leftright").is_empty());
    assert!(page.matches(generation, "\u{fffc}").is_empty());
    assert_eq!(page.matches(generation, "😀"), [[2, 15, 2]]);
}

#[test]
fn marks_belong_to_their_text_and_follow_the_selection() {
    let page = TestPage::new(r#"VStack { Text("a") Text("b") }"#);
    let texts = [typed("one two one"), typed("one")];
    let (generation, ..) = page.shown(&[], &texts);
    let matches = page.matches(generation, "one");
    assert_eq!(matches, [[0, 0, 3], [0, 8, 3], [1, 0, 3]]);
    let first = [0., 0., 30., 20.];
    let marks = page.marks(generation, &matches, Some(matches[1])).unwrap();
    assert_eq!(marks, [(0, vec![first], vec![[80., 0., 30., 20.]]), (1, vec![first], vec![])]);
    let mixed = [matches[2], matches[0], matches[2]];
    assert_eq!(page.marks(generation, &mixed, None).unwrap(), [(1, vec![first, first], vec![]), (0, vec![first], vec![])]);
    assert_eq!(page.marks(generation, &[], None), Some(Vec::new()));
    for wrong in [[0, 0, 12], [0, 10, 2], [0, 1, 0], [2, 0, 1]] {
        assert_eq!(page.marks(generation, &[matches[0], wrong], None), None, "{wrong:?}");
    }
    assert_eq!(page.marks(generation, &matches[..1], Some(matches[1])), None);
    assert_eq!(page.marks(generation - 1, &matches, None), None);
    page.shown(&[], &texts);
    assert_eq!(page.marks(generation, &matches, None), None);
}

#[test]
fn pieces_of_one_text_share_its_marks() {
    let page = TestPage::new(r#"VStack { Text("a") Text("b") }"#);
    let (generation, ..) = page.shown(&[], &[letters("aXa", false, &[1..2]), typed("a")]);
    let matches = page.matches(generation, "a");
    assert_eq!(matches, [[0, 0, 1], [1, 0, 1], [2, 0, 1]]);
    let [near, far] = [[0., 0., 10., 20.], [20., 0., 10., 20.]];
    assert_eq!(page.marks(generation, &matches, None).unwrap(), [(0, vec![near, far], vec![]), (1, vec![near], vec![])]);
}

#[test]
fn a_match_is_scrolled_into_view_both_ways() {
    let page = TestPage::new(r#"ScrollView { VStack(alignment: .leading, spacing: 0) {
        Rect().frame(width: 10, height: 1000)
        ScrollView(.horizontal) { HStack(spacing: 0) { Rect().frame(width: 800, height: 10) Text("needle") Rect().frame(width: 800, height: 10) } }.frame(width: 300, height: 40)
        Rect().frame(width: 10, height: 1000)
    } }"#);
    let (generation, ..) = page.shown(&[], &[typed("needle")]);
    let mut reply = page.ask("findReveal", &[Int(generation), List(vec![Int(0), Int(0), Int(6)]), Double(2.)]).unwrap();
    assert_eq!(reply.count(), 0);
    let (_, across, x) = (reply.count(), reply.bytes(1)[0], reply.number());
    assert_eq!((across, x), (1, 680.));
    let (_, across, y) = (reply.count(), reply.bytes(1)[0], reply.number());
    assert_eq!((across, reply.is_at_end()), (0, true));
    assert!((700. ..1000.).contains(&y), "{y}");
    assert!(page.ask("findReveal", &[Int(generation + 1), List(vec![Int(0), Int(0), Int(6)]), Double(2.)]).is_none());
    assert!(page.ask("findReveal", &[Int(generation), List(vec![Int(0), Int(0), Int(7)]), Double(2.)]).is_none());
}

#[test]
fn a_match_taller_than_its_inner_scroll_shows_its_first_line_in_the_middle() {
    let page = TestPage::new(r#"ScrollView { VStack(alignment: .leading, spacing: 0) {
        Rect().frame(width: 10, height: 300)
        ScrollView { VStack(alignment: .leading, spacing: 0) { Rect().frame(width: 10, height: 180) Text("needle").frame(height: 240) Rect().frame(width: 10, height: 180) } }.frame(height: 100)
        Rect().frame(width: 10, height: 300)
    } }"#);
    page.live(|live| {
        let surface = bridge::Surface { viewport: Size { width: 360., height: 300. }, ..live.surface };
        bridge::perform(live, surface, &[], &[], Output::Advance).unwrap();
    });
    let lines = (0..6).flat_map(|line| [Int(line), Int(1), Double(0.), Double(line as f64 * 40.), Double(10.), Double(40.), Int(line)]);
    let (generation, ..) = page.shown(&[], &[List(vec![word("needle"), Bool(false), List(lines.collect())])]);
    let mut reply = page.ask("findReveal", &[Int(generation), List(vec![Int(0), Int(0), Int(6)]), Double(2.)]).unwrap();
    assert_eq!(reply.count(), 0);
    let mut target = || (reply.count(), reply.bytes(1)[0], reply.number());
    let (inner, outer) = (target(), target());
    assert_ne!(inner.0, outer.0);
    assert_eq!([(inner.1, inner.2), (outer.1, outer.2)], [(0, 150.), (0, 200.)]);
    assert!(reply.is_at_end());
}

fn ink(text: &str, hidden: &[(i64, i64)], runs: &[(i64, i64, [f64; 4], &[(i64, f64, f64)])]) -> V {
    let hidden = hidden.iter().flat_map(|&(start, end)| [Int(start), Int(end)]).collect();
    let runs = runs.iter().map(|(upper, line, sides, letters)| {
        let head = [Int(*upper), Int(*line)].into_iter().chain(sides.map(Double));
        List(head.chain(letters.iter().flat_map(|&(start, x, step)| [Int(start), Double(x), Double(1.), Double(step)])).collect())
    });
    List(vec![word(text), Bool(false), List(hidden), List(runs.collect())])
}

fn told(answer: V, room: usize) -> (Vec<Glyph>, usize, u8) {
    let found = answer.with(|answer| reading(answer, WHOLE, room)).unwrap();
    (found.pieces.into_iter().flat_map(|piece| piece.glyphs.clone()).collect(), found.cost, found.omitted)
}

#[test]
fn a_letter_stands_on_the_baseline_and_ends_at_the_next_cluster() {
    let find = |text: &str, gaps: &[(i64, i64)], starts: &[i64], upper, x, step, ascent| {
        let letters: Vec<_> = starts.iter().map(|&start| (start, x, step)).collect();
        told(ink(text, gaps, &[(upper, 3, [100., 50., ascent, 2.], &letters)]), 99).0
    };
    let ends = |starts: &[i64]| {
        let mut found: Vec<_> = find("abcdefghi", &[], starts, 9, 0., 10., 8.).iter().map(|glyph| (glyph.units.start, glyph.units.end)).collect();
        found.sort_unstable();
        found
    };
    assert_eq!(ends(&[4, 5, 7]), [(4, 5), (5, 7), (7, 9)]);
    assert_eq!(ends(&[7, 5, 4]), [(4, 5), (5, 7), (7, 9)]);
    assert_eq!(ends(&[4, 4, 6]), [(4, 6), (4, 6), (6, 9)]);
    assert!(ends(&[]).is_empty());
    let rect = |advance| sides(vec![find("abc", &[], &[1], 2, 20., advance, 8.)[0].frame])[0];
    assert_eq!(rect(10.), [120., 41., 10., 10.]);
    assert_eq!(rect(-10.), [110., 41., 10., 10.]);
    let wide = &find("abc", &[], &[1], 3, 0., 10., 8.)[0];
    assert_eq!((wide.units.clone(), wide.line), (1..3, 3));
    for (start, end) in [(-1, 1), (1, 1), (2, 1), (2, 4)] {
        assert!(find("abc", &[], &[start], end, 0., 10., 8.).is_empty(), "{start} {end}");
    }
    assert!(find("abc", &[], &[0], 1, 0., 10., -2.).is_empty());
    assert!(find("abc", &[], &[0], 1, f64::INFINITY, 10., 8.).is_empty());
    let spoiler = [(2, 4), (90, 95)];
    let shown = |start, end| find("abcdef", &spoiler, &[start], end, 0., 10., 8.).len();
    assert_eq!([shown(0, 2), shown(1, 3), shown(3, 4), shown(4, 5)], [1, 0, 0, 1]);
    let picture = |start, end| find("a\u{fffc}b", &[], &[start], end, 0., 10., 8.).len();
    assert_eq!([picture(1, 2), picture(0, 2), picture(2, 3)], [0, 0, 1]);
}

#[test]
fn a_shortened_text_keeps_the_clusters_of_the_whole_one() {
    let shown = [5, 5, 4, 2, 0, 0].map(|start| (start, 15., -6.));
    let runs = [(7, -1, [0.; 4], [0, 2, 4, 5].map(|start| (start, 0., 0.)).to_vec()), (7, 3, [0., 20., 10., 2.], shown.to_vec())];
    let runs: Vec<_> = runs.iter().map(|(upper, line, sides, letters)| (*upper, *line, *sides, letters.as_slice())).collect();
    let (found, cost, omitted) = told(ink("abcd\u{fffc}ef", &[(3, 4)], &runs), 10);
    assert_eq!(found.iter().map(|glyph| glyph.units.clone()).collect::<Vec<_>>(), [0..2, 0..2, 5..7, 5..7]);
    assert_eq!(sides(vec![found[0].frame])[0], [9., 9., 6., 12.]);
    assert_eq!((cost, omitted), (10, 0));
    let (whole, kept) = ([(0, 0., 0.), (2, 0., 0.), (4, 0., 0.)], [(0, 0., 5.), (4, 5., 5.)]);
    let (found, ..) = told(ink("abcdef", &[], &[(6, -1, [0.; 4], &whole), (6, 0, [0., 20., 10., 2.], &kept)]), 9);
    assert_eq!(found.iter().map(|glyph| glyph.units.clone()).collect::<Vec<_>>(), [0..2, 4..6]);
}

#[test]
fn runs_that_pass_the_limit_are_left_out_as_a_whole() {
    let two = |start| [(start, 0., 5.), (start + 1, 5., 5.)];
    let sides = [0., 10., 8., 2.];
    let (first, second) = (two(0), two(2));
    let text = |room| {
        let (found, cost, omitted) = told(ink("abcd", &[], &[(2, 0, sides, &first), (4, 0, sides, &second)]), room);
        (found.len(), cost, omitted)
    };
    assert_eq!([text(4), text(3), text(1)], [(4, 4, 0), (2, 3, LIMIT), (0, 1, LIMIT)]);
    let covered = List(vec![word("ab"), Bool(false), List(Vec::new()), List(vec![Int(3)])]);
    assert_eq!((told(covered.clone(), 3).1, told(covered.clone(), 3).2, told(covered, 2).2), (3, 0, LIMIT));
}

#[test]
fn letters_that_a_host_draws_are_placed_in_the_text_without_its_padding() {
    let page = TestPage::new(r#"ScrollView { VStack(alignment: .leading, spacing: 0) {
        Rect().frame(width: 10, height: 1000)
        Text("needle").padding(20)
        Rect().frame(width: 10, height: 1000)
    } }"#);
    let target = |has_trees| {
        page.ask("findTexts", &[List(Vec::new()), Bool(has_trees)]).unwrap();
        let (generation, ..) = page.read(&[typed("need")], 100);
        let mut reply = page.ask("findReveal", &[Int(generation), List(vec![Int(0), Int(0), Int(4)]), Double(2.)]).unwrap();
        (reply.count(), reply.count(), reply.bytes(1)[0], reply.number()).3
    };
    assert_eq!(target(false) - target(true), 20. + (16. - 20.) / 2.);
}

#[test]
fn a_host_that_draws_letters_searches_rows_that_could_not_be_typeset() {
    let page = TestPage::new(r#"ScrollView { List { for i in [1] key i { VStack { Spinner() Text("row old") } } } }"#);
    let found = |query: &str, has_trees| {
        let mut reply = page.ask("findOpen", &[Int(page.list()), word(query), Null, Bool(has_trees)]).unwrap();
        let id = reply.count() as i64;
        let told = page.finish(id).0;
        (told.status, told.found)
    };
    assert_eq!([found("row", false), found("old", false), found("row", true)], [(1, 1), (1, 1), (2, 0)]);
}

#[test]
fn a_host_that_draws_letters_gets_each_text_with_its_look() {
    let page = TestPage::new(&ROWS.replace(r#".frame(height: 32)"#, r#".padding(4).frame(height: 32)"#));
    let mut reply = page.ask("findOpen", &[Int(page.list()), word("row"), Null, Bool(false)]).unwrap();
    let id = reply.count() as i64;
    page.finish(id);
    let leaf = |reply: &mut Reply, text: &str| {
        assert_eq!((reply.number(), reply.number()), (40., 16.));
        let length = reply.count();
        assert!(reply.bytes(length).windows(text.len()).any(|part| part == text.as_bytes()));
    };
    let mut texts = page.ask("findTexts", &[List(Vec::new()), Bool(false)]).unwrap();
    let mut mounted = Vec::new();
    while !texts.is_at_end() {
        let name = (texts.count() as u32, texts.count() as u32);
        assert_eq!(texts.bytes(1), [0]);
        leaf(&mut texts, &format!("row {} Needle", mounted.len()));
        mounted.push(name);
    }
    with_page_snapshot(page.0, |s| {
        let items = s.session.instances();
        let named = items.iter().enumerate().filter(|(_, item)| item.kind == Kind::Text as u8).map(|(at, item)| (item.node.0, crate::mac_display::name(items, at)));
        assert_eq!(named.collect::<Vec<_>>(), mounted);
    });
    let (generation, ..) = page.read(&(0..mounted.len()).map(row("old")).collect::<Vec<_>>(), 10_000);
    let mut shown = page.ask("findShown", &[Int(id), Int(0), Int(generation)]).unwrap();
    assert_eq!([shown.count(), shown.count(), shown.count()], [0, 0, 3]);
    let marks = page.marks(generation, &[[1, 0, 3]], None).unwrap();
    assert_eq!(marks, [(1, vec![[0., 0., 30., 16.]], vec![])]);
}

pub(crate) fn row_tree(id: u64, node: u32, index: u32) -> Vec<u8> {
    TestPageRef(id).tree(node, index)
}

struct TestPageRef(u64);

impl TestPageRef {
    fn tree(&self, node: u32, index: u32) -> Vec<u8> {
        let handle = crate::page::find::<PageHandle>(self.0).unwrap();
        let mut guard = handle.lock().unwrap();
        let page = &mut guard.as_mut().unwrap().page;
        let list = page.snapshot().unwrap().session.instances().iter().find(|i| i.node.0 == node).unwrap().identity;
        let written = page.with_session(|session| {
            session.project_search_row(list, index, None, MOST_NODES, |row| {
                let mut w = Writer(key(row, 1).unwrap());
                queries::write_row_tree(row, &PageLayout::default(), 1, &mut w).unwrap();
                Ok(w.0)
            })
        });
        written.unwrap()
    }
}
#[test]
fn a_secret_or_a_covered_text_gives_neither_a_match_nor_a_count() {
    let page = TestPage::new(r#"ScrollView { List { for i in range(0, 100) key i {
        VStack { Text("||needle||").markdown("rich") Text(spans: [["text": "needle", "spoiler": true]]) Text("needle").foreground("\#00000000") Text("needle \(i)").foreground("\#000000ff") }
    } } }"#);
    let (id, _) = page.open("needle", Null).unwrap();
    assert_eq!(page.finish(id).0.found, 100);
    let secret = TestPage::new(r#"ScrollView { List { for i in range(0, 100) key i { Text("needle").secretText("x") } } }"#);
    let (id, _) = secret.open("needle", Null).unwrap();
    assert_eq!(secret.finish(id).0.found, 0);
}

#[test]
fn a_text_with_a_line_limit_counts_once_its_row_is_built() {
    let page = TestPage::new(r#"ScrollView { List(spacing: 0) { for i in range(0, 100) key i {
        VStack { if i == 0 || i == 99 { Text("needle \(i)") } else { if i == 50 { Text("needle far").lineLimit(1) } else { Text("row \(i)") } } }.frame(height: 30)
    } } }"#);
    let (id, _) = page.open("needle", Null).unwrap();
    assert_eq!(page.finish(id).0, Told { status: 1, processed: 100, found: 2 });
    let order = || {
        let mut reply = page.ask("findOrder", &[Int(id)]).unwrap();
        (0..reply.count()).map(|_| reply.count() as i64).collect::<Vec<_>>()
    };
    let step = |from: V, to: i64, forward: bool| {
        let mut reply = page.ask("findStep", &[Int(id), from, Int(to), Bool(forward)]).unwrap();
        (!reply.is_at_end()).then(|| reply.count())
    };
    let first = order();
    assert_eq!(first.len(), 2);
    assert_eq!(step(Null, first[0], true), None);
    assert_eq!(step(Int(first[0]), first[1], true), Some(50));
    assert_eq!(step(Int(first[1]), first[0], false), Some(50));
    assert_eq!(step(Int(first[1]), first[0], true), None, "from the last row to the first nothing is passed");
    let mut target = page.ask("findPendingTarget", &[Int(id), Int(50)]).unwrap();
    assert!(!target.is_at_end(), "the page tells where to scroll");
    let scroll = with_page_snapshot(page.0, |s| s.session.instances().iter().position(|i| i.kind == Kind::Scroll as u8).unwrap()).unwrap() as u32;
    page.live(|live| bridge::perform(live, live.surface, &[], &[bridge::Scroll { instance: scroll, distance: 1450. }], Output::Advance).unwrap());
    let mounted = page.ask("findTexts", &[List(Vec::new()), Bool(true)]).unwrap().0.len() / 8;
    let texts: Vec<String> = with_page_snapshot(page.0, |s| {
        let items = s.session.instances();
        let layout = s.layout;
        items.iter().enumerate().filter(|(_, item)| item.kind == Kind::Text as u8).map(|(at, _)| layout.searched_text(s.session, at as u32).unwrap().unwrap().text).collect()
    })
    .unwrap();
    assert_eq!(texts.len(), mounted);
    page.read(&texts.iter().map(|text| typed(text)).collect::<Vec<_>>(), 100_000);
    let grown = order();
    assert_eq!(grown.len(), 3);
    assert_eq!((grown[0], grown[2]), (first[0], first[1]), "the matches that were known keep their names and order");
    assert_eq!(step(Int(first[0]), grown[1], true), None);
}

#[test]
fn a_spoiler_that_the_host_names_as_open_is_read() {
    let page = TestPage::new(r#"ScrollView { List(spacing: 0) { for i in range(0, 3) key i { Text(spans: [["text": "before "], ["text": "secret", "spoiler": true]]) } } }"#);
    let name = with_page_snapshot(page.0, |s| s.session.instances().iter().filter(|item| item.kind == Kind::Text as u8).nth(1).unwrap().identity.0).unwrap();
    let node = page.list();
    let found = |open: Vec<V>| {
        let mut reply = page.ask("findOpen", &[Int(node), word("secret"), Null, Bool(true), Null, List(open)]).unwrap();
        let id = reply.count() as i64;
        page.finish(id).0.found
    };
    assert_eq!(found(Vec::new()), 0);
    assert_eq!(found(vec![Int(name as i64)]), 1);
}

#[test]
fn letters_that_a_picture_replaces_are_not_read() {
    let page = TestPage::new(r#"ScrollView { List(spacing: 0) { for i in range(0, 3) key i { Text(spans: [["text": "x", "image": "photo"], ["text": "y", "emoji": "1"], ["text": " needle"]]) } } }"#);
    for (query, found) in [("x", 0), ("y", 0), ("needle", 3)] {
        let (id, _) = page.open(query, Null).unwrap();
        assert_eq!(page.finish(id).0.found, found, "{query}");
    }
}

#[test]
fn stepping_backward_across_wrap_passes_the_nearest_pending_row_before_wrapping() {
    let page = TestPage::new(r#"ScrollView { List(spacing: 0) { for i in range(0, 100) key i {
        VStack { if i == 30 || i == 70 { Text("needle \(i)") } else { if i == 10 || i == 90 { Text("needle far").lineLimit(1) } else { Text("row \(i)") } } }.frame(height: 30)
    } } }"#);
    let (id, _) = page.open("needle", Null).unwrap();
    assert_eq!(page.finish(id).0, Told { status: 1, processed: 100, found: 2 });
    let mut reply = page.ask("findOrder", &[Int(id)]).unwrap();
    let found: Vec<_> = (0..reply.count()).map(|_| reply.count() as i64).collect();
    assert_eq!(found.len(), 2);
    let step = |from: V, to: i64, forward: bool| {
        let mut reply = page.ask("findStep", &[Int(id), from, Int(to), Bool(forward)]).unwrap();
        (!reply.is_at_end()).then(|| reply.count())
    };
    assert_eq!(step(Int(found[0]), found[1], false), Some(10));
    assert_eq!(step(Int(found[1]), found[0], true), Some(90));
    assert_eq!(step(Null, found[1], false), Some(90));
    assert_eq!(step(Null, found[0], true), Some(10));

    let single = TestPage::new(r#"ScrollView { List(spacing: 0) { for i in range(0, 100) key i {
        VStack { if i == 50 { Text("needle \(i)") } else { if i == 10 || i == 90 { Text("needle far").lineLimit(1) } else { Text("row \(i)") } } }.frame(height: 30)
    } } }"#);
    let (id, _) = single.open("needle", Null).unwrap();
    assert_eq!(single.finish(id).0, Told { status: 1, processed: 100, found: 1 });
    let mut reply = single.ask("findOrder", &[Int(id)]).unwrap();
    let found: Vec<_> = (0..reply.count()).map(|_| reply.count() as i64).collect();
    assert_eq!(found.len(), 1);
    let only = found[0];
    let step_single = |from: V, forward: bool| {
        let mut reply = single.ask("findStep", &[Int(id), from, Int(only), Bool(forward)]).unwrap();
        (!reply.is_at_end()).then(|| reply.count())
    };
    assert_eq!(step_single(Int(only), false), Some(10));
    assert_eq!(step_single(Int(only), true), Some(90));

    let at_zero = TestPage::new(r#"ScrollView { List(spacing: 0) { for i in range(0, 100) key i {
        VStack { if i == 0 || i == 70 { Text("needle \(i)") } else { if i == 80 || i == 90 { Text("needle far").lineLimit(1) } else { Text("row \(i)") } } }.frame(height: 30)
    } } }"#);
    let (id, _) = at_zero.open("needle", Null).unwrap();
    assert_eq!(at_zero.finish(id).0, Told { status: 1, processed: 100, found: 2 });
    let mut reply = at_zero.ask("findOrder", &[Int(id)]).unwrap();
    let found: Vec<_> = (0..reply.count()).map(|_| reply.count() as i64).collect();
    let mut reply = at_zero.ask("findStep", &[Int(id), Int(found[0]), Int(found[1]), Bool(false)]).unwrap();
    assert_eq!((!reply.is_at_end()).then(|| reply.count()), Some(90));

    let inner = TestPage::new(r#"ScrollView { List(spacing: 0) { for i in range(0, 100) key i {
        VStack { if i == 30 || i == 70 { Text("needle \(i)") } else { if i == 40 || i == 60 { Text("needle far").lineLimit(1) } else { Text("row \(i)") } } }.frame(height: 30)
    } } }"#);
    let (id, _) = inner.open("needle", Null).unwrap();
    assert_eq!(inner.finish(id).0, Told { status: 1, processed: 100, found: 2 });
    let mut reply = inner.ask("findOrder", &[Int(id)]).unwrap();
    let found: Vec<_> = (0..reply.count()).map(|_| reply.count() as i64).collect();
    let mut reply = inner.ask("findStep", &[Int(id), Int(found[1]), Int(found[0]), Bool(false)]).unwrap();
    assert_eq!((!reply.is_at_end()).then(|| reply.count()), Some(60));
}

#[test]
fn a_place_in_a_shortened_list_is_found_again_at_the_same_position() {
    let page = TestPage::new(r#"
        state items = range(0, 100)
        state value = "old"
        ScrollView { List(spacing: 0) {
            for i in items key i {
                VStack(alignment: .leading) { Text("row \(i) Needle \(value)").id("row_\(i)") }.frame(height: 32)
            }
        } }.id("scroll")
    "#);
    page.live(|live| {
        let surface = bridge::Surface { viewport: Size { width: 360., height: 100. }, ..live.surface };
        bridge::perform(live, surface, &[], &[], Output::Advance).unwrap();
    });
    let finished = || {
        let mut reply = page.ask("findOpen", &[Int(page.list()), word("needle"), Null, Bool(true), Null, List(Vec::new())]).unwrap();
        let (id, total) = (reply.count() as i64, reply.count());
        let told = loop {
            let (told, _) = page.rows(id, 8).unwrap();
            if told.status != 0 { break told; }
        };
        assert_eq!((told.status, told.processed, told.found), (1, total, total));
        let mut order = page.ask("findOrder", &[Int(id)]).unwrap();
        let matches: Vec<_> = (0..order.count()).map(|_| order.count() as i64).collect();
        assert!(order.is_at_end());
        assert_eq!(matches.len(), total);
        (id, matches)
    };
    let (first, matches) = finished();
    assert_eq!(matches.len(), 100);
    let location = V::Raw(page.ask("findPlace", &[Int(first), Int(matches[41])]).unwrap().0);
    page.set(0, List((0..90).map(Int).collect()));
    assert!(page.rows(first, 0).is_none());
    assert!(page.ask("findEnd", &[Int(first)]).is_some());
    let (next, matches) = finished();
    assert_eq!(matches.len(), 90);
    let mut found = page.ask("findPlace", &[Int(next), location]).unwrap();
    assert_eq!(found.count() as i64, matches[41]);
    assert!(found.is_at_end());
}

#[test]
fn two_lists_in_one_scroll_keep_their_search_rows_apart() {
    let page = TestPage::new(r#"ScrollView { VStack {
        List { for i in range(0, 3) key i { Text("one") } }
        List { for i in range(0, 3) key i { Text("two") } }
    } }"#);
    page.live(|live| {
        let surface = bridge::Surface { viewport: Size { width: 360., height: 100. }, ..live.surface };
        bridge::perform(live, surface, &[], &[], Output::Advance).unwrap();
    });
    let lists: Vec<i64> = with_page_snapshot(page.0, |snapshot| {
        snapshot.session.instances().iter().filter(|i| snapshot.session.lazy_rows(i.identity).is_some()).map(|i| i.node.0.into()).collect()
    }).unwrap();
    assert_eq!(lists.len(), 2);
    let basis = List(vec![Int(1), Int(0), Int(0), Double(1.), word(""), word("")]);
    for (node, found) in lists.into_iter().zip([3, 0]) {
        let mut reply = page.ask("findOpen", &[Int(node), word("one"), basis.clone(), Bool(true), Null, List(Vec::new())]).unwrap();
        let id = reply.count() as i64;
        assert_eq!(reply.count(), 3);
        assert!(reply.is_at_end());
        assert_eq!(page.finish(id).0, Told { status: 1, processed: 3, found });
        let mut order = page.ask("findOrder", &[Int(id)]).unwrap();
        assert_eq!(order.count(), found);
        for _ in 0..found { order.count(); }
        assert!(order.is_at_end());
        assert!(page.ask("findEnd", &[Int(id)]).is_some());
    }
}

extern "C" fn finds(host: u64, kind: u32, request: u64, length: usize) {
    if kind != host::FOUND_TEXT {
        return host::tests::native(host, kind, request, length);
    }
    let answer = host::with_fast_request(request, <[u8]>::to_vec).unwrap_or_else(|| (*crate::find::<Vec<u8>>(request).unwrap()).clone());
    let start = answer.windows(4).position(|at| at == b"row ").unwrap();
    let end = start + answer[start..].windows(6).position(|at| at == b"Needle").unwrap() + 6;
    let mut w = Writer(b"LPI1".to_vec());
    let letters = (0..end - start).flat_map(|unit| [Int(unit as i64), Int(1), Double(unit as f64), Double(0.), Double(1.), Double(10.), Int(0)]);
    List(vec![word(std::str::from_utf8(&answer[start..end]).unwrap()), Bool(false), List(letters.collect())]).write(&mut w);
    assert!(host::answer(request, Some(&w.0)));
}

#[test]
fn changing_a_short_article_restarts_the_hosts_completed_search() {
    let source = r#"
state items = [1]
ScrollView { List(spacing: 0) { for i in items key i {
    Text("row \(i) Needle").frame(height: 32)
} } }
"#;
    let opened = bridge::open_hosted(Some(&test_document(source)), 2, Some(&host::tests::opening()), host::Asker::new(1, finds));
    let page = TestPage(opened.id);
    let next = || {
        let mut reply = page.ask("findNext", &[Int(4)]).unwrap();
        (reply.bytes(1)[0], reply.count())
    };
    page.ask("findText", &[word("needle"), List(Vec::new()), Bool(false)]).unwrap();
    assert_eq!(next(), (1, 1));
    for count in [3, 1, 2] {
        page.set(0, List((1..=count).map(Int).collect()));
        assert_eq!(next().0, 0);
        let mut result = next();
        while result.0 == 0 { result = next(); }
        assert_eq!(result, (1, count as usize));
        page.set(0, List((1..=count).map(Int).collect()));
        assert_eq!(next(), result);
    }
}

#[test]
fn the_page_finds_reveals_and_marks_a_text_itself() {
    let opened = bridge::open_hosted(Some(&test_document(ROWS)), 2, Some(&host::tests::opening()), host::Asker::new(1, finds));
    let page = TestPage(opened.id);
    let basis = || List(vec![Int(1)]);
    let next = || {
        let mut reply = page.ask("findNext", &[Int(64)]).unwrap();
        (reply.bytes(1)[0], reply.count(), reply.count() as u32)
    };
    let finish = || loop {
        let told = next();
        if told.0 != 0 { return told; }
    };
    let marked = || page.live(|live| {
        live.show_found();
        live.page.snapshot().unwrap().session.instances().iter().enumerate().filter_map(|(at, _)| {
            let snapshot = live.page.snapshot().unwrap();
            let marks = snapshot.layout.found_marks(snapshot.layout.element(at)?);
            (!marks.is_empty()).then(|| marks.iter().map(|mark| mark.1[3]).collect::<Vec<_>>())
        }).collect::<Vec<_>>()
    });
    assert!(page.ask("findNext", &[Int(4)]).is_none());
    page.ask("findText", &[word("needle"), basis(), Bool(false)]).unwrap();
    assert!(marked().is_empty());
    assert_eq!(finish(), (1, 100, u32::MAX));
    let seen = marked();
    assert!(!seen.is_empty() && seen.iter().flatten().all(|&ink| ink == 0.18));
    assert!(page.ask("findSelect", &[Int(100)]).is_none());
    page.ask("findSelect", &[Int(70)]).unwrap();
    assert_eq!(marked().into_iter().flatten().filter(|&ink| ink == 0.4).count(), 1);
    let top = page.live(|live| {
        let snapshot = live.page.snapshot().unwrap();
        let at = live.page.named_instance("scroll").unwrap();
        snapshot.layout.layout.tree.offset(snapshot.layout.element(at as usize).unwrap()).y
    });
    assert!((70. * 32. - top - 240.).abs() < 240., "{top}");
    assert_eq!(next(), (1, 100, 70));
    page.set(1, word("new"));
    assert!(marked().is_empty());
    assert_eq!(finish(), (1, 100, 70));
    page.ask("findText", &[Null, Null, Bool(false)]).unwrap();
    assert!(page.live(|live| live.finder.is_none() && live.find.searches.is_empty()));
    assert!(marked().is_empty());
}

#[test]
fn the_first_complete_count_includes_visible_one_line_titles() {
    let source = r#"
ScrollView { List(spacing: 0) { for i in range(0, 3) key i {
    Text("row \(i) Needle hidden").lineLimit(1).frame(height: 32)
} } }
"#;
    let opened = bridge::open_hosted(Some(&test_document(source)), 2, Some(&host::tests::opening()), host::Asker::new(1, finds));
    let page = TestPage(opened.id);
    for (query, count) in [("hidden", 0), ("needle", 3), ("row", 3), ("hidden", 0)] {
        page.ask("findText", &[word(query), List(Vec::new()), Bool(false)]).unwrap();
        let next = || {
            let mut answer = page.ask("findNext", &[Int(4)]).unwrap();
            (answer.bytes(1)[0], answer.count())
        };
        let mut first = next();
        while first.0 == 0 { first = next(); }
        assert_eq!(first, (1, count), "{query}");
        page.live(|live| live.show_found());
        assert_eq!(next(), first);
    }
}

#[test]
fn a_host_without_letters_still_reveals_the_text() {
    let opened = bridge::open_hosted(Some(&test_document(ROWS)), 2, Some(&host::tests::opening()), host::Asker::new(1, host::tests::native));
    let page = TestPage(opened.id);
    page.ask("findText", &[word("needle"), List(Vec::new()), Bool(false)]).unwrap();
    while page.ask("findNext", &[Int(64)]).unwrap().bytes(1)[0] == 0 {}
    page.ask("findSelect", &[Int(70)]).unwrap();
    page.live(|live| live.show_found());
    let mut reply = page.ask("findNext", &[Int(1)]).unwrap();
    assert_eq!((reply.bytes(1)[0], reply.count(), reply.count()), (1, 100, 70));
}

#[test]
fn kept_marks_follow_the_visible_part_of_their_texts() {
    let source = r#"
state tall = 32.0
ScrollView { List(spacing: 0) { for i in range(0, 100) key i {
    VStack(alignment: .leading) { Text("row \(i) Needle") }.frame(height: tall).clip()
} } }.id("scroll")
"#;
    let opened = bridge::open_hosted(Some(&test_document(source)), 2, Some(&host::tests::opening()), host::Asker::new(1, finds));
    let page = TestPage(opened.id);
    let finish = || while page.ask("findNext", &[Int(64)]).unwrap().bytes(1)[0] == 0 {};
    let find = || {
        page.ask("findText", &[word("needle"), List(vec![Int(1)]), Bool(false)]).unwrap();
        finish();
    };
    let marked = || page.live(|live| {
        live.show_found();
        let snapshot = live.page.snapshot().unwrap();
        let marks = |at| snapshot.layout.element(at).map(|element| snapshot.layout.found_marks(element).to_vec());
        (0..snapshot.session.instances().len()).filter_map(marks).filter(|marks| !marks.is_empty()).collect::<Vec<_>>()
    });
    find();
    for (tall, height) in [(32., 10.), (6., 6.), (4., 4.), (32., 10.)] {
        page.set(0, Double(tall));
        finish();
        let kept = marked();
        assert!(!kept.is_empty() && kept.iter().flatten().all(|mark| mark.0.height == height), "{tall} {kept:?}");
        find();
        assert_eq!(marked(), kept);
    }
}
