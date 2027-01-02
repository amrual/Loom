use super::{letters::fonts, *};
use crate::desktop::text::tests as engine;
use std::{mem, sync::Mutex};

const PAGE: [f64; 2] = [400., 900.];
const TEXTS: [u32; 12] = [0, 8, 10, 14, 19, 20, 22, 23, 25, 28, 30, 31];

static ASKED: Mutex<Vec<u32>> = Mutex::new(Vec::new());
static LETTERS: Mutex<Vec<u8>> = Mutex::new(Vec::new());
/// The rows and the shown words with its link, as an app that draws its text answers them.
static LINKED: Mutex<Option<[Vec<u8>; 2]>> = Mutex::new(None);

extern "C" fn changed() {}

extern "C" fn app(page: u64, kind: u32, request: u64, length: usize) {
    ASKED.lock().unwrap().push(kind);
    if matches!(kind, 6 | 27) {
        return;
    }
    if kind == 13 {
        let mut name = vec![0; length];
        assert!(loom_bridge::loom_bridge_read(request, name.as_mut_ptr(), length));
        if name.get(4..) == Some(b"photo") {
            let packet = [b"LPI1".to_vec(), list(&[num(37.), num(18.)])].concat();
            assert!(loom_bridge::loom_page_answer(request, packet.as_ptr(), packet.len()));
        }
        return;
    }
    let letters = LETTERS.lock().unwrap().clone();
    if kind == 10 && !letters.is_empty() {
        let packet = [&b"LPI1"[..], &letters].concat();
        assert!(loom_bridge::loom_page_answer(request, packet.as_ptr(), packet.len()));
        return;
    }
    if let Some([rows, shown]) = LINKED.lock().unwrap().as_ref() {
        let link = list(&[flag(false), text("https://example.com"), vec![0]]);
        if let Some(value) = [(19, &link), (28, rows), (30, shown)].into_iter().find_map(|(asked, value)| (asked == kind).then_some(value)) {
            let packet = [&b"LPI1"[..], value].concat();
            assert!(loom_bridge::loom_page_answer(request, packet.as_ptr(), packet.len()));
            return;
        }
    }
    answer(page, kind, request, length);
}

pub(super) fn opened(source: &str, fonts: Vec<u8>) -> Page {
    crate::desktop::fonts::loom_host_on_fonts(changed);
    ASKED.lock().unwrap().clear();
    LETTERS.lock().unwrap().clear();
    placed(Page::shown(PAGE, test_page::open_with(source, &[], fonts, app, &["drawsTexts"])))
}

fn placed(mut page: Page) -> Page {
    let options = [flag(true), flag(true), flag(true), int(250), int(16384), int(64), flag(true), list(&[])];
    page.request(&[text("place"), page.surface(), list(&options), list(&[]), list(&[]), flag(false), int(0), vec![0]]);
    page.frame(0.5);
    page
}

fn asked_texts() -> usize {
    let asked = mem::take(&mut *ASKED.lock().unwrap());
    asked.iter().filter(|kind| TEXTS.contains(kind)).count()
}

pub(super) fn places(page: &Page) -> Vec<[f64; 4]> {
    frames_of(page, loom_render::Kind::Text)
}

fn frames_of(page: &Page, kind: loom_render::Kind) -> Vec<[f64; 4]> {
    loom_bridge::with_page_snapshot(page.id, |shown| {
        let items = shown.session.instances().iter().enumerate();
        items
            .filter(|(_, item)| item.kind == kind as u8)
            .map(|(index, _)| {
                let frame = shown.layout.shifted_frame(shown.layout.element(index).unwrap());
                [frame.x, frame.y, frame.width, frame.height]
            })
            .collect()
    })
    .unwrap()
}

#[cfg(target_os = "linux")]
#[test]
fn a_page_places_its_texts_where_the_app_measured_them() {
    const RECORDED: &str = include_str!("recorded_texts.txt");
    let _guard = exclusive();
    engine::install_bundled();
    let page = opened(include_str!("recorded_texts.loom"), vec![0]);
    let found = places(&page);
    let rows = found.chunks(2).map(|row| {
        let [[_, top, ..], [_, y, w, h]] = [row[0], row[1]].map(|frame| frame.map(f64::trunc));
        format!("{w} {h} {}", y - top)
    });
    let rows = rows.collect::<Vec<_>>();
    let known = RECORDED.lines().flat_map(|line| line.split(", ")).collect::<Vec<_>>();
    assert_eq!(rows.len(), 360);
    assert_eq!(known.len(), rows.len());
    for (index, (row, known)) in rows.iter().zip(known).enumerate() {
        assert_eq!(row, known, "row {index}");
    }
    assert_eq!(asked_texts(), 0);
}

#[test]
fn a_page_asks_its_app_only_for_the_texts_that_rust_does_not_lay_out() {
    let _guard = exclusive();
    let open = |content: &str| {
        let page = opened(&format!("VStack {{ {content} }}"), vec![0]);
        assert!(!places(&page).is_empty());
        asked_texts()
    };
    for content in [
        r#"Text(spans: [["text": "x", "image": "photo"], ["text": " and words"]])"#,
        r#"Text { Span("🙂").emoji("photo") }"#,
        r#"Text("").secretText("word")"#,
        r#"Text("Plain words").font(.title)"#,
        r#"Text("**Bold** and `code`").markdown()"#,
        r#"Text(spans: [["text": "a link", "link": "x"], ["text": "quoted", "quote": ["id": "q"]], ["text": "hidden", "spoiler": true]])"#,
        r#"HStack(alignment: .firstBaseline) { Text("Small") Text("Large").font(size: 30) }"#,
        r#"for i in range(80) key i { Text("Row \(i)") }"#,
    ] {
        assert_eq!(open(content), 0, "{content}");
    }
    for content in [
        r#"Text(spans: [["text": "x", "host": "caption", "gen": 1]])"#,
    ] {
        assert!(open(content) > 0, "{content}");
    }
}

const CANARY: &str = "qz7-Σαβ-\u{5d0}🏔";

#[cfg(target_os = "linux")]
#[test]
fn private_labels_leave_no_text_in_output_diagnostics_or_disk_caches() {
    use std::{env, fs, process::Command};
    let folder = crate::desktop::test_folder::TestFolder::new();
    let home = folder.path("");
    fs::create_dir(&home).unwrap();
    let case = format!("{}::a_private_label_never_becomes_a_shared_text_or_a_host_diagnostic", module_path!().split_once("::").unwrap().1);
    let result = Command::new(env::current_exe().unwrap())
        .args([&case, "--exact", "--nocapture"])
        .current_dir(&home)
        .env("HOME", &home)
        .env("XDG_CACHE_HOME", &home)
        .env("TMPDIR", &home)
        .env("RUST_BACKTRACE", "1")
        .output().unwrap();
    let clean = |bytes: &[u8]| !bytes.windows(CANARY.len()).any(|part| part == CANARY.as_bytes());
    assert!(clean(&result.stdout) && clean(&result.stderr));
    assert!(result.status.success() && String::from_utf8_lossy(&result.stdout).contains("1 passed"));
    let mut folders = vec![std::path::PathBuf::from(home)];
    while let Some(dir) = folders.pop() {
        for entry in fs::read_dir(dir).unwrap() {
            let file = entry.unwrap();
            let kind = file.file_type().unwrap();
            if kind.is_dir() {
                folders.push(file.path());
            } else if kind.is_file() {
                assert!(clean(&fs::read(file.path()).unwrap()));
            }
        }
    }
}

#[test]
fn a_private_label_never_becomes_a_shared_text_or_a_host_diagnostic() {
    use crate::desktop::text::private::*;
    thread_local! {
        static OWNER: Cell<u64> = const { Cell::new(0) };
        static LEAKED: Cell<bool> = const { Cell::new(false) };
    }
    extern "C" fn private(page: u64, kind: u32, request: u64, length: usize) {
        let mut bytes = vec![0; length];
        if !loom_bridge::loom_bridge_read(request, bytes.as_mut_ptr(), length)
            || bytes.windows(CANARY.len()).any(|part| part == CANARY.as_bytes())
        {
            LEAKED.set(true);
        }
        if kind == 29 && OWNER.get() != 0 {
            let mut value = CANARY.as_bytes().to_vec();
            value.push(1);
            value.extend(OWNER.get().to_le_bytes());
            loom_bridge::loom_page_answer(request, value.as_ptr(), value.len());
        } else {
            app(page, kind, request, length);
        }
    }
    let _guard = exclusive();
    engine::install_bundled();
    crate::desktop::fonts::loom_host_on_fonts(changed);
    ASKED.lock().unwrap().clear();
    let open = |supplied| {
        let args = test_page::open_with(r#"VStack(alignment: .leading) {
            Text("").secretText("pin", format: "[%@] %@")
            HStack(alignment: .firstBaseline) { Text("").secretText("pin").lineLimit(1).lineBreak(.middle).frame(width: 32) Text("R") }
        }"#, &[], vec![0], private, &["drawsTexts"]);
        OWNER.set(if supplied { args.0 } else { 0 });
        let page = placed(Page::shown(PAGE, args));
        loom_text_private_end_frame(page.id, 0., false, false);
        page
    };
    let a = open(true);
    let b = open(false);
    assert!(places(&a)[0][2] > places(&b)[0][2]);
    let first = loom_text_private_block(a.id, 0);
    assert_ne!(first, 0);
    let second = loom_text_private_block(a.id, 1);
    assert_ne!(second, 0);
    let width = crate::desktop::text::loom_text_line_width(second, 0);
    assert!(width > 0. && width <= 32., "{width}");
    assert_eq!(loom_text_private_block(b.id, 0), 0);
    engine::assert_private(CANARY);
    let c = open(true);
    assert_ne!(loom_text_private_block(c.id, 0), first);
    assert_eq!(places(&a), places(&c));
    assert!(observed(&c, &[text("textAt"), way_to(&c, loom_render::Kind::Text, 0), num(6.), num(6.)]).is_none());
    assert_eq!(asked_texts(), 0);
    assert!(!LEAKED.get());
    loom_text_private_forget(a.id);
    assert_eq!(crate::desktop::text::loom_text_ascent(first), 0.);
    assert_ne!(loom_text_private_block(c.id, 0), 0);
    loom_text_private_forget(c.id);
    engine::assert_private(CANARY);
}

#[test]
fn pictures_use_their_width_but_emoji_and_missing_images_keep_the_placeholder() {
    let _guard = exclusive();
    let page = opened(r#"VStack(alignment: .leading) {
        Text { Span("x").image("photo") }
        Text { Span("x").image("missing") }
        Text { Span("x").emoji("photo") }
        Text("x")
    }"#, vec![0]);
    let labels = places(&page);
    assert_eq!(labels[0][2], 37.);
    assert!(labels[3][2] > 0. && labels[3][2] < 37.);
    assert_eq!(labels[1][2..], labels[3][2..]);
    assert_eq!(labels[2][2..], labels[3][2..]);
    assert_eq!(ASKED.lock().unwrap().iter().filter(|&&kind| kind == 13).count(), 4);
    assert_eq!(asked_texts(), 0);
    let emoji = opened(r#"VStack { Text { Span("x").emoji("photo") } }"#, vec![0]);
    assert_eq!(places(&emoji)[0][2..], labels[3][2..]);
    assert!(!ASKED.lock().unwrap().contains(&13));
    assert_eq!(asked_texts(), 0);
}

#[test]
fn a_page_whose_app_measures_its_texts_still_asks_it_after_another_page_drew_its_own() {
    let _guard = exclusive();
    let source = r#"VStack { Text("Plain words") Segments(titles: ["One"], selected: 0) }"#;
    drop(opened(source, vec![0]));
    assert_eq!(asked_texts(), 0);
    placed(Page::hosted(source, PAGE, &[], vec![0], app));
    assert!(asked_texts() > 0);
}

#[test]
fn the_titles_of_segments_are_measured_where_they_are_drawn() {
    let _guard = exclusive();
    let page = opened(r#"VStack { Segments(titles: ["One", "Two hundred"], selected: 0) Text("Below") }"#, vec![0]);
    assert!(!places(&page).is_empty());
    assert_eq!(asked_texts(), 0);
}

#[test]
fn a_page_answers_a_press_on_its_link_and_its_spoiler_itself() {
    let _guard = exclusive();
    let (mut page, [x, y, width, height]) = words_page(
        r#"Text("see [the link](https://example.com)").markdown().onLink { emit("open", url) }
        Text(spans: [["text": "hidden words", "spoiler": true]]).selectable()"#,
    );
    page.click([x + 2., y + height / 2.]);
    assert!(page.calls.is_empty());
    page.click([x + width - 3., y + height / 2.]);
    assert_eq!(page.calls, ["open https://example.com"]);
    let covered = inside(&mut page, 1, 0.5);
    select_in(&mut page, 1, covered, 3, None, None).unwrap();
    assert_eq!(copied(&page), "");
    page.click(covered);
    page.frame(5.);
    select_in(&mut page, 1, covered, 3, None, None).unwrap();
    assert_eq!(copied(&page), "hidden words");
    assert_eq!(asked_texts(), 0);
}

#[test]
fn a_page_knows_where_its_letters_stand() {
    let _guard = exclusive();
    let page = opened(r#"Physics { Text("Hi you").letters().id("word") }.frame(width: 200, height: 100)"#, vec![0]);
    let [_, _, width, height] = places(&page)[0];
    let letters = loom_bridge::with_page_snapshot(page.id, |shown| {
        let at = shown.session.instances().iter().position(|item| item.kind == loom_render::Kind::Text as u8).unwrap();
        let text = shown.layout.physical_letters(shown.layout.element(at).unwrap());
        text.map(|text| text.letters.iter().map(|letter| (letter.units.clone(), letter.frame)).collect::<Vec<_>>())
    }).unwrap().unwrap_or_default();
    assert_eq!(letters.iter().map(|(units, _)| units.start).collect::<Vec<_>>(), [0, 1, 3, 4, 5]);
    let mut end = 0.;
    for (_, frame) in letters {
        assert!(frame.x >= end && frame.width > 0. && frame.height <= height, "{frame:?}");
        end = frame.x + frame.width;
    }
    assert!((end - width).abs() <= 1., "{end} {width}");
    assert_eq!(asked_texts(), 0);
}

#[test]
fn a_hint_that_starts_with_a_dot_has_no_room_for_a_password() {
    let _guard = exclusive();
    let page = opened(r#"state name = ""
        state word = "one"
        VStack {
            TextField("• abc def ghi", text: $name).placeholderLines(3).frame(width: 110)
            TextField("• abc def ghi", text: $name).secure().placeholderLines(3).frame(width: 110)
            TextField("• abc def ghi", text: $word).secure().placeholderLines(3).frame(width: 110)
        }"#, vec![0]);
    let fields = frames_of(&page, loom_render::Kind::TextField);
    assert_eq!(fields.iter().map(|field| field[3]).collect::<Vec<_>>(), [28.; 3]);
}

#[test]
fn a_page_sizes_and_aligns_its_fields_itself() {
    use loom_render::Kind::{TextField, TokenField};
    let _guard = exclusive();
    let page = opened(r#"state name = ""
        state note = "one\ntwo\nthree"
        VStack {
            HStack(alignment: .firstBaseline) { Text("Name") TextField("Name", text: $name).frame(width: 90) }
            TextField("Note", text: $note).lineLimit(2).frame(width: 200)
            TextField("Note", text: $note).lineLimit(5).frame(width: 200)
            TextField("one two three four", text: $name).placeholderLines(3).frame(width: 60)
            TokenField("To", text: $name, tokens: [["id": 1, "title": "Christopher"], ["id": 2, "title": "Alexander"]]).frame(width: 150)
        }"#, vec![0]);
    let fields = frames_of(&page, TextField);
    assert_eq!(places(&page)[0][1] - fields[0][1], 5.);
    assert_eq!(fields.iter().map(|field| field[3]).collect::<Vec<_>>(), [28., 42., 57., 57.]);
    assert_eq!(frames_of(&page, TokenField)[0][3], 82.);
    assert_eq!(asked_texts(), 0);
}

fn way_to(page: &Page, kind: loom_render::Kind, index: usize) -> Vec<u8> {
    loom_bridge::with_page_snapshot(page.id, |s| {
        let items = s.session.instances();
        let mut at = (0..items.len()).filter(|&at| items[at].kind == kind as u8).nth(index);
        let mut steps = Vec::new();
        while let Some(index) = at {
            steps.push([int(items[index].node.0.into()), int(0), vec![0]]);
            at = items[index].parent.map(|parent| parent as usize);
        }
        steps.reverse();
        list(&steps.concat())
    }).unwrap()
}

const LOOK: i64 = 0;
const DRAG: i64 = -1;
const GROW: i64 = -2;

struct Taken {
    covered: bool,
    range: std::ops::Range<usize>,
    text: String,
}

impl Taken {
    fn part(&self) -> &str { &self.text[self.range.clone()] }
}

fn observed(page: &Page, request: &[Vec<u8>]) -> Option<Vec<u8>> {
    let packet = [b"LPI1".to_vec(), list(request)].concat();
    let answer = loom_bridge::loom_page_observe(page.id, packet.as_ptr(), packet.len());
    (answer.state == 0).then(|| read(answer))
}

fn taken(reply: &[u8]) -> Taken {
    let mut reader = Reader(reply);
    let (covered, start, end) = (reader.byte() == 1, reader.count(), reader.count());
    Taken { covered, range: start..end, text: reader.text() }
}

fn select(page: &mut Page, at: [f64; 2], mode: i64, given: Option<std::ops::Range<usize>>, letters: Option<Vec<u8>>) -> Option<Taken> {
    select_in(page, 0, at, mode, given, letters)
}

fn select_in(page: &mut Page, index: usize, at: [f64; 2], mode: i64, given: Option<std::ops::Range<usize>>, letters: Option<Vec<u8>>) -> Option<Taken> {
    let [x, y, ..] = places(page)[index];
    let given = given.map_or(vec![0], |range| list(&[int(range.start as i64), int(range.end as i64)]));
    let ask = list(&[int(mode), num(at[0] - x), num(at[1] - y), given, letters.unwrap_or(vec![0]), num(at[0]), num(at[1])]);
    let way = way_to(page, loom_render::Kind::Text, index);
    observed(page, &[text("markText"), way, ask]).map(|reply| taken(&reply))
}

fn copied(page: &Page) -> String {
    observed(page, &[text("selectionCopy")]).map_or(String::new(), |reply| Reader(&reply).text())
}

fn inside(page: &mut Page, index: usize, part: f64) -> [f64; 2] {
    let [x, y, width, height] = places(page)[index];
    [x + width * part, y + height / 2.]
}

fn dragged_over(page: &mut Page, from: (usize, f64), to: (usize, f64)) -> String {
    let (start, end) = (inside(page, from.0, from.1), inside(page, to.0, to.1));
    select_in(page, from.0, start, 1, None, None).unwrap();
    select_in(page, from.0, end, DRAG, None, None).unwrap();
    copied(page)
}

pub(super) fn clicked(page: &mut Page, at: [f64; 2], clicks: i64) -> String {
    select(page, at, clicks, None, None).map_or(String::new(), |taken| taken.part().to_owned())
}

fn dragged(page: &mut Page, from: [f64; 2], to: [f64; 2]) -> String {
    select(page, from, 1, None, None).unwrap();
    select(page, to, DRAG, None, None).unwrap().part().to_owned()
}

fn words_page(content: &str) -> (Page, [f64; 4]) {
    let at = content.rfind("\n        VStack").map_or(0, |found| found + 1);
    let (head, body) = content.split_at(at);
    let page = opened(&format!("{head}VStack(alignment: .leading) {{ {body} }}"), vec![0]);
    let frame = places(&page)[0];
    (page, frame)
}

#[test]
fn a_measured_quote_matches_the_laid_out_one() {
    let _guard = exclusive();
    let spans = r#"[["text": "site", "quote": ["id": "c", "code": true, "header": "Swift", "link": "copy"]], ["text": "\nafter"]]"#;
    let page = opened(&format!(r#"
    import text
    let spans = {spans}
    VStack {{
        Text(spans: spans).font(size: 13)
        Image("probe").frame(width: text.measure(spans, ["size": 13, "rendered": true], 200)[0], height: text.measure(spans, ["size": 13, "rendered": true], 200)[1])
        Image("letters").frame(width: text.measure(spans, 13, 200)[0], height: text.measure(spans, 13, 200)[1])
    }}
    "#), vec![0]);
    let unquoted = opened(r#"VStack { Text(spans: [["text": "site\nafter"]]).font(size: 13) }"#, vec![0]);
    let size = |[_, _, width, height]: [f64; 4]| [width, height];
    let (coded, plain) = (size(places(&page)[0]), size(places(&unquoted)[0]));
    let images = frames_of(&page, loom_render::Kind::Image);
    let [measured, letters] = [size(images[0]), size(images[1])];
    assert_eq!(letters, plain);
    assert_eq!(measured, coded);
    assert!(measured[0] > plain[0]);
    assert!(measured[1] > plain[1] + 20.);
}

#[test]
fn a_link_opens_where_its_naturally_aligned_line_is_drawn() {
    let _guard = exclusive();
    let placed = |align: &str| {
        let (mut page, [x, y, _, height]) = words_page(&format!(
            r#"Text(spans: [["text": "A long English heading\n"], ["text": "שלום", "link": "home"]]).font(size: 13).textAlign({align}).frame(width: 260).onLink {{ emit("open", url) }}"#
        ));
        let row = y + height * 0.75;
        let found: Vec<_> = (0..260).map(|step| x + f64::from(step) + 0.5).filter(|&at| pointed(&mut page, 0, [at, row]).link.is_some()).collect();
        (page, found, row)
    };
    let (_, leading, _) = placed(".leading");
    let (mut page, natural, row) = placed(".natural");
    assert!(leading.len() > 10 && natural.len() > 10 && leading[leading.len() - 1] < natural[0], "{leading:?} {natural:?}");
    page.click([leading[leading.len() / 2], row]);
    assert!(page.calls.is_empty(), "{:?}", page.calls);
    page.click([natural[natural.len() / 2], row]);
    assert_eq!(page.calls, ["open home"]);
}

#[test]
fn a_closed_spoiler_takes_the_whole_line_box_until_its_link_is_revealed() {
    let _guard = exclusive();
    let (mut page, [x, y, width, height]) = words_page(
        r#"Text(spans: [["text": "Public\n"], ["text": "Secret", "link": "open", "spoiler": true]]).font(size: 13).lineHeight(points: 40).textAlign(.center).frame(width: 240).onLink { emit("open", url) }"#,
    );
    let middle = x + width / 2.;
    let top = (0..(height * 10.) as i32).map(|row| y + f64::from(row) / 10.).find(|&row| pointed(&mut page, 0, [middle, row]).facts & 4 != 0).unwrap();
    assert!(top - y > height / 4. && top - y < height / 2., "{top} {y} {height}");
    let word = [middle, y + height * 0.75];
    page.click(word);
    page.frame(5.);
    let above = pointed(&mut page, 0, [middle, top + 0.5]);
    assert_eq!(above.facts & 4, 0);
    assert!(above.link.is_none());
    let (target, _, _, [_, link_top, _, _]) = pointed(&mut page, 0, word).link.unwrap();
    assert_eq!(target, "open");
    assert!(link_top > top + 0.5 - places(&page)[0][1], "{link_top} {top}");
}

#[test]
fn a_picture_under_a_spoiler_is_selected_once_revealed() {
    let _guard = exclusive();
    let (mut page, [x, y, width, height]) =
        words_page(r##"Text { Span("⭐").image("badge").color("#0088ff80").spoiler() }.selectable().frame(width: 300, height: 100).textAlign(.center)"##);
    let middle = [x + width / 2., y + height / 2.];
    assert_eq!(clicked(&mut page, middle, 2), "⭐");
    assert_eq!(copied(&page), "");
    page.click(middle);
    page.frame(5.);
    assert_eq!(clicked(&mut page, middle, 2), "⭐");
    assert_eq!(copied(&page), "⭐");
}

#[test]
fn a_drag_both_ways_from_the_middle_takes_the_whole_text() {
    let _guard = exclusive();
    for (content, shown, rows) in [
        (r#"Text("plain words here").selectable()"#, "plain words here", 1.),
        (r#"Text("abc אבג דה def").selectable()"#, "abc אבג דה def", 1.),
        ("Text(\"first\r\\nsecond\").selectable()", "first\r\nsecond", 2.),
        (r#"Text(spans: [["text": "one\ntwo\nthree", "quote": ["id": "q"]]]).selectable()"#, "one\ntwo\nthree", 3.),
        (r#"Text(spans: [["text": "seen "], ["text": "secret", "spoiler": true]]).selectable()"#, "seen secret", 1.),
        (r#"Text("**bold** and [a link](https://example.com)").markdown().selectable()"#, "bold and a link", 1.),
        (r#"Text(spans: [["text": "before "], ["text": "x", "image": "photo"], ["text": " after"]]).selectable()"#, "before x after", 1.),
    ] {
        let (mut page, [x, y, width, height]) = words_page(content);
        let from = [x + width / 2., y + height / rows / 2.];
        let tail = dragged(&mut page, from, [x + width + 50., y + height + 50.]);
        let head = dragged(&mut page, from, [x - 50., y - 50.]);
        assert_eq!(head + &tail, shown, "{content}");
    }
}

const SEVERAL: &str = r#"Text("one").selectable("page")
    Text("aside")
    Text("two").selectable("page")
    Text("own").selectable("never")
    Text("three").selectable("page")"#;

#[test]
fn a_drag_takes_several_texts_of_the_page_in_their_order() {
    let _guard = exclusive();
    let (mut page, _) = words_page(SEVERAL);
    assert_eq!(dragged_over(&mut page, (0, 0.01), (4, 0.99)), "one\ntwo\nthree");
    assert_eq!(dragged_over(&mut page, (4, 0.99), (0, 0.01)), "one\ntwo\nthree");
    assert_eq!(dragged_over(&mut page, (4, 0.99), (2, 0.01)), "two\nthree");
    let at = inside(&mut page, 3, 0.5);
    assert!(select_in(&mut page, 3, at, 2, None, None).is_none());
    assert_eq!(copied(&page), "two\nthree");
}

#[test]
fn a_frame_between_a_press_and_its_drag_keeps_the_press() {
    let _guard = exclusive();
    let (mut page, _) = words_page(SEVERAL);
    let (start, end) = (inside(&mut page, 0, 0.01), inside(&mut page, 2, 0.99));
    assert_eq!(select_in(&mut page, 0, start, 1, None, None).unwrap().part(), "");
    let home = way_to(&page, loom_render::Kind::Text, 0);
    let held = observed(&page, &[text("markText"), home, list(&[])]).unwrap();
    assert_eq!(taken(&held).part(), "");
    observed(&page, &[text("markText")]).unwrap();
    select_in(&mut page, 0, end, DRAG, None, None).unwrap();
    assert_eq!(copied(&page), "one\ntwo");
    observed(&page, &[text("markText")]).unwrap();
    assert_eq!(copied(&page), "");
    assert!(select_in(&mut page, 0, end, DRAG, None, None).is_none());
}

#[test]
fn a_shift_press_in_another_text_reaches_it() {
    let _guard = exclusive();
    let (mut page, _) = words_page(SEVERAL);
    let at = inside(&mut page, 0, 0.5);
    let word = select_in(&mut page, 0, at, 2, None, None).unwrap();
    let at = inside(&mut page, 4, 0.99);
    assert_eq!(select_in(&mut page, 0, at, GROW, Some(word.range), None).unwrap().part(), "one");
    assert_eq!(copied(&page), "one\ntwo\nthree");
}

#[test]
fn shift_with_an_arrow_moves_the_end_through_the_texts() {
    let _guard = exclusive();
    let (mut page, _) = words_page(SEVERAL);
    let at = inside(&mut page, 0, 0.5);
    select_in(&mut page, 0, at, 2, None, None).unwrap();
    let key = |page: &Page, right: bool| {
        observed(page, &[text("selectionKey"), vec![if right { 2 } else { 1 }]]).unwrap();
        copied(page)
    };
    assert_eq!(key(&page, true), "one\nt");
    assert_eq!(key(&page, true), "one\ntw");
    assert_eq!(key(&page, false), "one\nt");
    assert_eq!(key(&page, false), "one");
    assert_eq!(key(&page, false), "on");
}

#[test]
fn a_copy_leaves_out_the_letters_under_a_closed_spoiler() {
    let _guard = exclusive();
    for way in ["", "\"page\""] {
        let source = format!(r#"Text(spans: [["text": "a "], ["text": "secret", "spoiler": true], ["text": " b"]]).selectable({way})"#);
        let (mut page, _) = words_page(&source);
        let at = inside(&mut page, 0, 0.01);
        assert_eq!(select(&mut page, at, 3, None, None).unwrap().part(), "a secret b");
        assert_eq!(copied(&page), "a  b");
    }
}

#[test]
fn a_mark_of_the_app_is_the_selection_of_the_page() {
    let _guard = exclusive();
    let (mut page, _) = words_page(SEVERAL);
    let way = way_to(&page, loom_render::Kind::Text, 2);
    let at = inside(&mut page, 2, 0.5);
    assert_eq!(select_in(&mut page, 2, at, -4, Some(0..2), None).unwrap().part(), "tw");
    assert_eq!(copied(&page), "tw");
    assert!(select_in(&mut page, 2, at, -4, Some(0..40), None).is_none());
    dragged_over(&mut page, (0, 0.01), (2, 0.99));
    let home = way_to(&page, loom_render::Kind::Text, 0);
    let mark = vec![text("markText"), home.clone(), int(0), int(3), int(7)];
    assert_eq!(observed(&page, &mark), Some(vec![1]));
    assert_eq!(copied(&page), "one\ntwo");
    let held = observed(&page, &[text("markText"), home, list(&[])]).unwrap();
    assert_eq!(taken(&held).part(), "one");
    assert!(observed(&page, &[text("markText"), way.clone(), list(&[])]).is_some());
    let [_, _, width, height] = places(&mut page)[2];
    let under = |x| observed(&page, &[text("markText"), way.clone(), list(&[num(x), num(height / 2.)])]).is_some();
    assert_eq!([under(width / 2.), under(width + 90.)], [true, false]);
    observed(&page, &[text("markText")]).unwrap();
    assert_eq!(copied(&page), "");
}

#[test]
fn a_press_on_a_button_named_by_the_page_keeps_the_selection() {
    let _guard = exclusive();
    let (mut page, _) = words_page(
        r#"Text("one").id("words").selectable()
        Button { Text("keep") }.preservesTextSelectionOnPress("words")
        Button { Text("drop") }.preservesTextSelectionOnPress("other")
        Button { Text("plain") }"#,
    );
    let at = inside(&mut page, 0, 0.5);
    select(&mut page, at, 2, None, None).unwrap();
    let keeps = |page: &Page, index| observed(page, &[text("markText"), way_to(page, loom_render::Kind::Button, index), list(&[int(-3)])]).is_some();
    assert_eq!([0, 1, 2].map(|index| keeps(&page, index)), [true, false, false]);
}

#[test]
fn a_menu_copies_the_whole_selection_and_only_it_where_the_page_asks() {
    let _guard = exclusive();
    let (mut page, _) = words_page(
        r#"Text("one").selectable("page")
        Text("two").selectable("page").selectionOnlyTextMenu()"#,
    );
    let menu = |page: &Page, index, shown: &str| {
        let (no, yes, none) = (vec![1], vec![2], vec![0]);
        let way = way_to(page, loom_render::Kind::Text, index);
        let reply = observed(page, &[
            text("textMenu"), text(shown), no.clone(), none.clone(), list(&[none.clone(), none.clone()]), none, no.clone(), no.clone(), no, yes, way,
        ]).unwrap();
        let mut reader = Reader(&reply);
        for _ in 0..2 {
            for _ in 0..reader.count() { reader.count(); }
        }
        (reader.byte(), reader.text())
    };
    assert_eq!(menu(&page, 0, "one"), (0, "one".to_owned()));
    assert_eq!(menu(&page, 1, "two"), (8, String::new()));
    dragged_over(&mut page, (0, 0.01), (1, 0.99));
    assert_eq!(menu(&page, 0, "one"), (4, "one\ntwo".to_owned()));
    assert_eq!(menu(&page, 1, "two"), (12, "one\ntwo".to_owned()));
}

#[test]
fn a_drag_over_a_cut_row_stops_before_the_ellipsis() {
    let _guard = exclusive();
    let shown = "a long row of words that cannot fit in the narrow frame";
    let (mut page, [x, y, width, height]) = words_page(&format!(r#"Text("{shown}").lineLimit(1).frame(width: 120).selectable()"#));
    let from = [x + 2., y + height / 2.];
    let taken = dragged(&mut page, from, [x + width + 500., y + height + 50.]);
    assert!(!taken.is_empty() && shown.starts_with(&taken) && taken.len() < shown.len() / 2, "{taken}");
}

#[test]
fn a_double_click_takes_one_word_where_words_have_no_spaces_between_them() {
    let _guard = exclusive();
    for (shown, words) in [
        ("我们明天去北京大学图书馆看书", &["我们", "明天", "去", "北京", "大学", "图书", "馆", "看书"][..]),
        ("新しい写真を送ってください", &["新しい", "写真", "を", "送", "って", "くだ", "さい"]),
        ("ภาษาไทยง่าย", &["ภาษา", "ไทย", "ง่าย"]),
        ("ordinary words", &["ordinary", " ", "words"]),
    ] {
        let (mut page, [x, y, width, height]) = words_page(&format!(r#"Text("{shown}").selectable()"#));
        let mut found: Vec<String> = (0..width as usize)
            .map(|step| clicked(&mut page, [x + step as f64 + 0.5, y + height / 2.], 2))
            .filter(|word| !word.is_empty())
            .collect();
        found.dedup();
        assert_eq!(found, words);
    }
}

#[test]
fn a_double_click_finds_each_word_beside_a_padded_background() {
    let _guard = exclusive();
    for background in ["", ".background(.red)", ".background(.red, padding: 10)", ".background(.red, padding: 0)", ".badge(.red)", ".pill(.red)"] {
        let (mut page, [x, y, width, height]) = words_page(&format!(r#"Text {{ Span("one "); Span("two"){background}; Span(" three") }}.selectable()"#));
        let mut found: Vec<String> = (0..width as usize)
            .map(|step| clicked(&mut page, [x + step as f64 + 0.5, y + height / 2.], 2))
            .filter(|word| !word.trim().is_empty())
            .collect();
        found.dedup();
        assert_eq!(found, ["one", "two", "three"], "{background}");
    }
}

#[test]
fn a_triple_click_takes_the_paragraph_under_the_pointer() {
    let _guard = exclusive();
    let (mut page, [x, y, _, height]) = words_page(r#"Text("first line\nsecond line").selectable()"#);
    assert_eq!(clicked(&mut page, [x + 4., y + height / 4.], 3), "first line");
    assert_eq!(clicked(&mut page, [x + 4., y + height * 0.75], 3), "second line");
}

#[test]
fn a_double_click_finds_the_words_of_an_indented_first_line_where_they_are_drawn() {
    let _guard = exclusive();
    let words = |indent: &str, row: f64, shift: f64| {
        let (mut page, [x, y, width, height]) = words_page(&format!(r#"Text("alpha beta\ngamma delta"){indent}.frame(width: 300).selectable()"#));
        (0..(width - shift) as usize)
            .step_by(3)
            .map(|step| clicked(&mut page, [x + shift + step as f64 + 0.5, y + height * row], 2))
            .collect::<Vec<_>>()
    };
    let plain = words("", 0.25, 39.);
    let indented = words(".firstLineIndent(39)", 0.25, 39.);
    assert!(plain.iter().any(|word| word == "beta"), "{plain:?}");
    assert_eq!(words("", 0.25, 0.)[..20], indented[..20]);
    assert_eq!(words("", 0.75, 0.)[..20], words(".firstLineIndent(39)", 0.75, 0.)[..20]);
}

#[test]
fn a_hidden_container_drops_the_selection() {
    let _guard = exclusive();
    let (mut page, [x, y, width, height]) = words_page(
        r#"state gone = false
        on hide() { gone = true }
        VStack(alignment: .leading) { Text("Hello brave world").selectable() }.hidden(gone)"#,
    );
    let at = [x + width / 2., y + height / 2.];
    assert_eq!(clicked(&mut page, at, 2), "brave");
    assert!(select(&mut page, [at[0] + 2., at[1]], DRAG, None, None).is_none());
    assert_eq!(select(&mut page, [at[0] + 3., at[1]], DRAG, None, None).unwrap().part(), "brave");
    assert_eq!(select(&mut page, at, DRAG, None, None).unwrap().part(), "brave");
    page.send(&[int(1), text("hide"), list(&[])]);
    page.frame(1.);
    assert!(select(&mut page, at, DRAG, None, None).is_none());
}

#[test]
fn a_double_click_takes_the_word_under_the_pointer_in_both_directions() {
    let _guard = exclusive();
    for words in [["one", "two", "three"], ["שלום", "עולם", "טוב"], ["שלום", "abc", "עולם"], ["one", "שלום", "two"]] {
        let (mut page, [x, y, width, height]) = words_page(&format!(r#"Text("{}").selectable()"#, words.join(" ")));
        let mut found: Vec<_> = (0..(width * 2.) as usize)
            .map(|step| clicked(&mut page, [x + step as f64 / 2. + 0.25, y + height / 2.], 2))
            .filter(|word| !word.trim().is_empty())
            .collect();
        found.dedup();
        if found[0] != words[0] { found.reverse(); }
        assert_eq!(found, words);
    }
}

#[test]
fn a_drag_after_a_double_click_takes_whole_words_past_the_end_of_the_line() {
    let _guard = exclusive();
    for (line, starts, ends) in [("one two", 4., 40.), ("שלום עולם", -4., -40.)] {
        let (_, [_, _, width, _]) = words_page(&format!(r#"Text("{line}").selectable()"#));
        let (mut page, [x, y, _, height]) = words_page(&format!(r#"Text("{line}\nthree").selectable()"#));
        let (near, far) = if ends > 0. { (x, x + width) } else { (x + width, x) };
        let row = y + height / 4.;
        assert_ne!(clicked(&mut page, [near + starts, row], 2), line);
        assert_eq!(select(&mut page, [far + ends, row], DRAG, None, None).unwrap().part(), line);
    }
}

#[test]
fn a_shift_press_grows_the_selection_and_never_loses_it() {
    let _guard = exclusive();
    let (mut page, [x, y, width, height]) = words_page(r#"Text("one two three\nfour").selectable()"#);
    let grown = |page: &mut Page, at, from| select(page, at, GROW, Some(from), None).unwrap().range;
    assert_eq!(grown(&mut page, [x + width - 1., y + height / 4.], 0..3), 0..13);
    assert_eq!(grown(&mut page, [x + 0.1, y + height / 4.], 4..7), 0..7);
    assert_eq!(grown(&mut page, [x + width - 1., y + height * 0.75], 0..3), 0..3);
    assert_eq!(grown(&mut page, [x + width + 50., y + height + 50.], 0..3), 0..3);
    assert!(select(&mut page, [x, y], GROW, Some(0..99), None).is_none());
    assert!(select(&mut page, [x, y], GROW, None, None).is_none());
}

#[test]
fn more_clicks_take_a_word_a_paragraph_or_the_whole_text() {
    let _guard = exclusive();
    let taken = |content: &str| {
        let (mut page, [x, y, _, _]) = words_page(content);
        [1, 2, 3, 4, 5].map(|clicks| clicked(&mut page, [x + 2., y + 4.], clicks))
    };
    assert_eq!(taken(r#"Text("one two three\nfour").selectable()"#), ["", "one", "one two three", "one", "one"]);
    assert_eq!(taken(r#"Text("one two three\nfour").selectable("all")"#), ["", "one two three\nfour", "one two three", "one two three\nfour", "one two three\nfour"]);
}

#[test]
fn a_look_finds_a_word_and_leaves_the_selection_alone() {
    let _guard = exclusive();
    let (mut page, [x, y, width, height]) = words_page(r#"Text("Hello brave world").selectable()"#);
    let row = y + height / 2.;
    assert_eq!(clicked(&mut page, [x + 2., row], 2), "Hello");
    let look = select(&mut page, [x + width / 2., row], LOOK, None, None).unwrap();
    assert!(look.covered);
    assert_eq!(look.part(), "brave");
    assert!(!select(&mut page, [x + width + 9., row], LOOK, None, None).unwrap().covered);
    assert_eq!(select(&mut page, [x + width / 2., row], DRAG, None, None).unwrap().part(), "Hello brave");
    let (mut plain, [x, y, _, height]) = words_page(r#"Text("Hello brave world")"#);
    assert_eq!(select(&mut plain, [x + 2., y + height / 2.], LOOK, None, None).unwrap().part(), "Hello");
    assert!(select(&mut plain, [x + 2., y + height / 2.], 2, None, None).is_none());
}

#[test]
fn a_press_on_the_header_of_a_quote_takes_nothing() {
    let _guard = exclusive();
    let (mut page, [x, y, _, height]) = words_page(r#"Text(spans: [["text": "let one = 1", "quote": ["id": "a", "header": "Swift"]]]).selectable()"#);
    assert_eq!(clicked(&mut page, [x + 20., y + 10.], 2), "");
    assert_eq!(clicked(&mut page, [x + 20., y + height - 10.], 2), "let");
}

#[test]
fn a_double_click_takes_the_link_that_the_app_names() {
    let _guard = exclusive();
    let (mut page, [x, y, width, height]) = words_page(r#"Text("see [one **two** three](https://example.com) now").markdown().selectable()"#);
    let row = y + height / 2.;
    let link = select(&mut page, [x + width / 2., row], 2, Some(4..17), None).unwrap();
    assert_eq!(link.part(), "one two three");
    assert_eq!(select(&mut page, [x + width + 30., row], DRAG, None, None).unwrap().part(), "one two three now");
}

#[test]
fn a_double_click_takes_the_whole_link_of_the_page() {
    let _guard = exclusive();
    let (mut page, [x, y, width, height]) = words_page(r#"Text("see [one **two** three](https://example.com) now").markdown().selectable()"#);
    assert_eq!(clicked(&mut page, [x + width / 2., y + height / 2.], 2), "one two three");
    assert_eq!(clicked(&mut page, [x + 3., y + height / 2.], 2), "see");
}

#[test]
fn a_double_click_beside_the_letters_of_a_link_takes_the_word() {
    let _guard = exclusive();
    let (mut page, [x, y, width, height]) =
        words_page(r#"Text("see [one two three](https://a.b) now").markdown().selectable().font(size: 13).lineHeight(points: 80)"#);
    assert_eq!(clicked(&mut page, [x + width / 2., y + 2.], 2), "two");
    let rows = (1..height as i32).map(|row| [x + width / 2., y + f64::from(row)]);
    let (on_link, beside): (Vec<_>, Vec<_>) = rows.partition(|&at| pointed(&mut page, 0, at).link.is_some());
    assert!(on_link.len() > 10 && beside.len() > 40, "{on_link:?}");
    assert!(on_link.into_iter().all(|at| clicked(&mut page, at, 2) == "one two three"));
    assert!(beside.into_iter().all(|at| clicked(&mut page, at, 2) == "two"));
}

struct Pointed {
    text: String,
    facts: u8,
    link: Option<(String, String, std::ops::Range<usize>, [f64; 4])>,
}

fn pointed(page: &mut Page, index: usize, [x, y]: [f64; 2]) -> Pointed {
    let [left, top, ..] = places(page)[index];
    let way = way_to(page, loom_render::Kind::Text, index);
    let reply = observed(page, &[text("textAt"), way, num(x - left), num(y - top)]).unwrap();
    let mut reader = Reader(&reply);
    let (text, facts) = (reader.text(), reader.byte());
    let link = (!reader.0.is_empty()).then(|| {
        let (target, title, start, end) = (reader.text(), reader.text(), reader.count(), reader.count());
        let frame: Vec<_> = reader.0.chunks(8).map(|part| f64::from_le_bytes(part.try_into().unwrap())).collect();
        (target, title, start..end, frame.try_into().unwrap())
    });
    Pointed { text, facts, link }
}

#[test]
fn a_page_tells_what_stands_at_a_point_of_its_text() {
    const LETTER: u8 = 1;
    const INSIDE: u8 = 2;
    const COVERED: u8 = 4;
    const LINKS: u8 = 8;
    const TOUCHED: u8 = 16;
    let _guard = exclusive();
    let (mut page, [x, y, width, height]) = words_page(
        r#"Text("see [one **two** three](https://a.b) or [four](https://a.b)").markdown()
        Text(spans: [["text": "hidden", "spoiler": true, "link": "under"]])
        Text(spans: [["text": "let one = 1", "quote": ["id": "a", "header": "Swift", "link": "copy"]]])
        Text("plain")"#,
    );
    let first = pointed(&mut page, 0, [x + 2., y + height / 2.]);
    assert_eq!((first.text.as_str(), first.facts), ("see one two three or four", LETTER | INSIDE | LINKS));
    assert!(first.link.is_none());
    for (at, range) in [(0.35, 4..17), (0.6, 4..17), (0.97, 21..25)] {
        let (target, title, found, [left, top, wide, high]) = pointed(&mut page, 0, [x + width * at, y + height / 2.]).link.unwrap();
        assert_eq!((target.as_str(), title.as_str(), found), ("https://a.b", "", range));
        assert!((left..left + wide).contains(&(width * at)) && top >= 0. && top + high <= height + 1., "{left} {top} {wide} {high}");
    }
    let beside = pointed(&mut page, 0, [x + width + 20., y + height / 2.]);
    assert!(beside.facts == LINKS && beside.link.is_none());
    let at = inside(&mut page, 1, 0.5);
    let covered = pointed(&mut page, 1, at);
    assert_eq!(covered.facts, LETTER | INSIDE | COVERED | LINKS | TOUCHED);
    assert!(covered.link.is_none());
    let [left, top, ..] = places(&page)[2];
    let header = pointed(&mut page, 2, [left + 20., top + 10.]);
    assert_eq!((header.text.as_str(), header.facts), ("let one = 1", INSIDE | LINKS));
    let (target, title, range, [_, _, _, bar]) = header.link.unwrap();
    assert_eq!((target.as_str(), title.as_str(), range), ("copy", "Swift", 0..0));
    assert!(bar > 10.);
    let at = inside(&mut page, 3, 0.5);
    let plain = pointed(&mut page, 3, at);
    assert!(plain.text == "plain" && plain.facts == LETTER | INSIDE && plain.link.is_none());
    assert_eq!(asked_texts(), 0);
}

#[test]
fn a_closed_spoiler_is_touched_one_point_above_and_below() {
    let _guard = exclusive();
    let (mut page, [x, y, width, height]) =
        words_page(r#"Text(spans: [["text": "hidden", "spoiler": true]]).font(size: 13).lineHeight(points: 40)"#);
    let mut reached = |fact: u8| {
        let rows = (-400..height as i32 * 10 + 400).map(|row| f64::from(row) / 10.);
        let rows: Vec<_> = rows.filter(|row| pointed(&mut page, 0, [x + width / 2., y + row]).facts & fact != 0).collect();
        [rows[0], rows[rows.len() - 1]]
    };
    let ([top, bottom], [above, below]) = (reached(4), reached(16));
    assert!(top > -39. && (top - above - 1.).abs() < 0.11 && (below - bottom - 1.).abs() < 0.11, "{above} {top} {bottom} {below}");
}

#[test]
fn a_cut_a_right_to_left_and_a_protected_text_are_found_at_their_painted_letters() {
    let _guard = exclusive();
    let mut page = opened(r#"VStack(alignment: .leading) {
        Text("one two three four").lineLimit(1).frame(width: 80)
        Text("see [one](https://a.b)").markdown()
        VStack { Text("see [one](https://a.b)").markdown() }.preventsCapture()
        Text("ראה [שלום](https://a.b)").markdown()
    }"#, vec![0]);
    let found = [[0.1, 0.9], [0.1, 0.9], [0.1, 0.9], [0.9, 0.1]].into_iter().enumerate().map(|(index, sides)| {
        let [left, top, width, height] = places(&page)[index];
        let mut at = |part| pointed(&mut page, index, [left + width * part, top + height / 2.]);
        let [first, last, beside] = [sides[0], sides[1], 1.1].map(&mut at);
        assert_eq!([first.facts & 3, last.facts & 3, beside.facts & 3], [3, 3, 0], "{index}");
        assert!(first.link.is_none() && beside.link.is_none(), "{index}");
        (last.text, last.link.map(|(target, _, range, _)| (target, range)))
    });
    let link = |range| Some(("https://a.b".to_owned(), range));
    let wanted = [("one two three four", None), ("see one", link(4..7)), ("see one", link(4..7)), ("ראה שלום", link(7..15))];
    assert_eq!(found.collect::<Vec<_>>(), wanted.map(|(text, link)| (text.to_owned(), link)));
}

#[test]
fn a_page_reads_its_painted_letters_for_a_search_without_the_shell() {
    const UNSUPPORTED: u8 = 2;
    let _guard = exclusive();
    let page = opened(r##"VStack(alignment: .leading) {
        Text("office fix").id("first")
        Text(spans: [["text": "open "], ["text": "secret", "spoiler": true], ["text": " clear", "color": "#ff000000"], ["text": " end"]])
        Text("start a very long hidden middle part end").lineLimit(1).truncation(.middle).frame(width: 110)
        Text("one\ntwo")
        Text("")
        Text("needle").foreground("#00000000")
        Text("a￼b")
        VStack { Text("PIN") }.preventsCapture()
        Text("covered").id("covered")
    }"##, vec![0]);
    let read = |limit| {
        assert_eq!(observed(&page, &[text("findTexts"), list(&[text("covered")]), vec![2]]), Some(Vec::new()));
        let reply = observed(&page, &[text("findGlyphs"), vec![0], int(limit), list(&[])]).unwrap();
        let mut reader = Reader(&reply);
        let (generation, omitted) = (reader.count() as i64, reader.byte());
        let segments: Vec<_> = (0..reader.count()).map(|_| (reader.count(), reader.text())).collect();
        (generation, omitted, segments)
    };
    let (generation, omitted, found) = read(1000);
    assert_eq!(omitted, UNSUPPORTED);
    let shown: Vec<_> = found.iter().map(|(start, string)| (*start, string.as_str())).collect();
    let [first, open, end, head, tail, lines, before, after, guarded] = shown[..] else { panic!("{shown:?}") };
    assert_eq!([first, open, end, lines], [(0, "office fix"), (0, "open "), (17, " end"), (0, "one\ntwo")]);
    assert_eq!([before, after, guarded], [(0, "a"), (2, "b"), (0, "PIN")]);
    assert!(head.0 == 0 && head.1.starts_with("start") && tail.0 > 20 && tail.1.ends_with("end"), "{shown:?}");
    let marks = |segment, start, length| {
        let reply = observed(&page, &[text("findMarks"), int(generation), list(&[int(segment), int(start), int(length)]), vec![0]]).unwrap();
        let mut reader = Reader(&reply);
        (reader.count() == 1).then(|| {
            let text = reader.count();
            (text, (0..reader.count()).map(|_| std::array::from_fn(|_| reader.number())).collect::<Vec<[f64; 4]>>())
        })
    };
    let (text, whole) = marks(0, 0, 10).unwrap();
    let letters: Vec<_> = (0..10).map(|at| marks(0, at, 1).unwrap().1[0]).collect();
    assert!(text == 0 && whole.len() == 1 && letters.iter().all(|letter| letter[2] > 0.));
    assert!((letters[9][0] + letters[9][2] - whole[0][0] - whole[0][2]).abs() < 0.01);
    assert!(letters.windows(2).all(|pair| pair[0] == pair[1] || (pair[0][0] + pair[0][2] - pair[1][0]).abs() < 0.5), "{letters:?}");
    assert_eq!(marks(5, 3, 1), None);
    let (_, lines) = marks(5, 0, 7).unwrap();
    assert!(lines.len() == 2 && lines[0][1] < lines[1][1]);
    let (_, omitted, few) = read(4);
    assert_eq!((omitted & 4, few), (4, vec![(0, "offi".to_owned())]));
    assert_eq!(asked_texts(), 0);
}

fn found_texts(page: &Page) -> Vec<(usize, String)> {
    observed(page, &[text("findTexts"), list(&[]), flag(true)]).unwrap();
    let reply = observed(page, &[text("findGlyphs"), vec![0], int(1 << 20), list(&[])]).unwrap();
    let mut reader = Reader(&reply);
    (reader.count(), reader.byte());
    (0..reader.count()).map(|_| (reader.count(), reader.text())).collect()
}

#[test]
fn a_search_reads_a_spoiler_once_it_is_open() {
    let _guard = exclusive();
    let (mut page, _) = words_page(r##"Text(spans: [["text": "open "], ["text": "secret", "spoiler": true], ["text": " clear", "color": "#ff000000", "spoiler": true], ["text": " end"]])"##);
    assert_eq!(found_texts(&page), [(0, "open ".to_owned()), (17, " end".to_owned())]);
    let covered = inside(&mut page, 0, 0.4);
    page.click(covered);
    page.frame(5.);
    assert_eq!(found_texts(&page), [(0, "open secret".to_owned()), (17, " end".to_owned())]);
}

#[test]
fn a_found_word_is_marked_and_revealed() {
    let _guard = exclusive();
    let page = opened(r#"ScrollView { VStack(alignment: .leading, spacing: 0) {
        Text("first")
        Rect().frame(width: 10, height: 3000)
        Text("a needle")
        Rect().frame(width: 10, height: 3000)
    } }"#, vec![0]);
    assert_eq!(found_texts(&page), [(0, "first".to_owned()), (0, "a needle".to_owned())]);
    let asked = |name, arguments: &[Vec<u8>]| observed(&page, &[&[text(name), int(1)], arguments].concat()).unwrap();
    let matches = asked("findMatches", &[text("needle")]);
    let mut reader = Reader(&matches);
    let place = [reader.count(), reader.count(), reader.count()];
    assert_eq!((place, reader.0.len()), ([1, 2, 6], 0));
    let place = list(&place.map(|number| int(number as i64)));
    let marks = asked("findMarks", &[place.clone(), vec![0]]);
    let mut reader = Reader(&marks);
    assert_eq!([reader.count(), reader.count(), reader.count()], [1, 1, 1]);
    let [x, _, width, height] = std::array::from_fn(|_| reader.number());
    assert!(x > 0. && width > 0. && height > 0., "{x} {width} {height}");
    let targets = asked("findReveal", &[place, test_page::num(2.)]);
    let mut reader = Reader(&targets);
    assert_eq!(reader.count(), 1);
    let (_, across, y) = (reader.count(), reader.byte(), reader.number());
    assert_eq!((across, reader.0.len()), (0, 0));
    assert!((2100. ..3100.).contains(&y), "{y}");
}

#[test]
fn a_closed_spoiler_stays_out_of_a_search_in_a_mixed_line() {
    let _guard = exclusive();
    for [before, covered, after] in [["", "שלום", " עולם"], ["עולם ", "שלום", ""], ["abc ", "שלום", " עולם"], ["שלום ", "abc", " עולם"], ["abc שלום ", "עולם 12", " def"]] {
        let spans = format!(r#"["text": "{before}"], ["text": "{covered}", "spoiler": true], ["text": "{after}"]"#);
        let (page, _) = words_page(&format!("Text(spans: [{spans}])"));
        let length = |text: &str| text.encode_utf16().count();
        let units: Vec<_> = [before, covered, after].concat().encode_utf16().collect();
        let (from, to) = (length(before), length(before) + length(covered));
        let mut found = Vec::new();
        for (at, string) in found_texts(&page) {
            assert!(string.encode_utf16().eq(units[at..at + length(&string)].iter().copied()), "{spans}");
            found.extend(at..at + length(&string));
        }
        found.sort_unstable();
        assert!(found.iter().copied().eq((0..from).chain(to..units.len())), "{spans} {found:?}");
    }
}

#[test]
fn a_long_line_and_many_marks_are_read_in_linear_time() {
    let _guard = exclusive();
    let spans = r#"["text": seen], ["text": covered, "spoiler": true], "#.repeat(256);
    let source = format!("state seen = \"\"\nstate covered = \"\"\nText(spans: [{spans}]).lineLimit(1)");
    let mut page = placed(Page::shown([2_000_000., 100.], test_page::open_with(&source, &[], vec![0], app, &["drawsTexts"])));
    let seen = "a".repeat(200);
    page.set("seen", text(&seen));
    page.set("covered", text(&"b".repeat(200)));
    page.frame(1.);
    let started = std::time::Instant::now();
    let found = found_texts(&page);
    assert!(started.elapsed().as_secs() < 10, "{:?}", started.elapsed());
    assert!(found.iter().map(|(at, string)| (*at, string)).eq((0..256).map(|at| (at * 400, &seen))));
}

#[test]
fn letters_are_refused_after_the_page_has_changed() {
    let _guard = exclusive();
    for changed in [r#"Text("PIN").secretText("key")"#, r#"Text("PIN").opacity(0)"#] {
        let mut page = opened(&format!("state is_changed = false\non change() {{ is_changed = true }}\nVStack {{ if is_changed {{ {changed} }} else {{ Text(\"A\") }} }}"), vec![0]);
        let list_texts = |page: &Page| assert!(observed(page, &[text("findTexts"), list(&[]), flag(true)]).is_some());
        let read = |page: &Page| observed(page, &[text("findGlyphs"), vec![0], int(10), list(&[])]);
        let texts = |reply: Vec<u8>| {
            let mut reader = Reader(&reply);
            (reader.count(), reader.byte());
            (0..reader.count()).map(|_| (reader.count(), reader.text())).collect::<Vec<_>>()
        };
        list_texts(&page);
        assert_eq!(texts(read(&page).unwrap()), [(0, "A".to_owned())]);
        page.send(&[int(1), text("change"), list(&[])]);
        assert_eq!(read(&page), None, "{changed}");
        for generation in [1, 2] {
            for old in [[text("findMatches"), int(generation), text("A")].as_slice(), &[text("findMarks"), int(generation), list(&[int(0), int(0), int(1)]), vec![0]]] {
                assert!(observed(&page, old).unwrap_or_default().is_empty(), "{changed} {generation}");
            }
        }
        list_texts(&page);
        assert_eq!(texts(read(&page).unwrap()), [], "{changed}");
    }
}

#[test]
fn every_found_letter_stands_where_it_is_painted_and_selected() {
    let _guard = exclusive();
    let wide = [".textAlign(.natural).fillWidth()", ".textAlign(.trailing).fillWidth()"];
    for (line, modifiers) in [("plain text", ""), ("שלום עולם", ""), ("one שלום two", ""), ("abc שלום", wide[0]), ("abc שלום", wide[1])] {
        let (page, [left, top, ..]) = words_page(&format!("Text(\"{line}\"){modifiers}.selectable()"));
        let (mut page, _, picture) = film(page, Vec::new());
        let picture = pixels(&picture);
        let inked: Vec<_> = picture.enumerate_pixels().filter(|(.., pixel)| *pixel != picture.get_pixel(399, 899)).map(|(x, ..)| f64::from(x)).collect();
        let mut places = Vec::new();
        observed(&page, &[text("findTexts"), list(&[]), flag(true)]).unwrap();
        let reply = observed(&page, &[text("findGlyphs"), vec![0], int(99), list(&[])]).unwrap();
        let generation = Reader(&reply).count() as i64;
        for (at, letter) in line.chars().enumerate() {
            let reply = observed(&page, &[text("findMarks"), int(generation), list(&[int(0), int(at as i64), int(1)]), vec![0]]).unwrap();
            let mut reader = Reader(&reply);
            assert_eq!((reader.count(), reader.count(), reader.count()), (1, 0, 1), "{line} {at}");
            let [x, y, width, height] = std::array::from_fn(|_| reader.number());
            places.extend([left + x, left + x + width]);
            let [from, to] = [0.1, 0.9].map(|part| [left + x + width * part, top + y + height / 2.]);
            assert_eq!(dragged(&mut page, from, to), letter.to_string(), "{line} {at}");
        }
        let edges = |places: &[f64]| [places.iter().copied().fold(f64::MAX, f64::min), places.iter().copied().fold(0., f64::max)];
        let (ink, letters) = (edges(&inked), edges(&places));
        assert!((ink[0] - letters[0]).abs() < 2. && (ink[1] + 1. - letters[1]).abs() < 2., "{line} {modifiers} {ink:?} {letters:?}");
    }
}

#[test]
fn covered_letters_take_no_room_of_a_search() {
    let _guard = exclusive();
    for (before, limit, omitted, found) in [(r#"Text("A")"#, 1, 0, 1), (r#"Text("A")"#, 0, 4, 0), ("", 0, 0, 0)] {
        let page = opened(&format!(r#"VStack {{ {before} Text(spans: [["text": "B", "spoiler": true]]) }}"#), vec![0]);
        observed(&page, &[text("findTexts"), list(&[]), flag(true)]).unwrap();
        let reply = observed(&page, &[text("findGlyphs"), vec![0], int(limit), list(&[])]).unwrap();
        let mut reader = Reader(&reply);
        assert_eq!((reader.count(), reader.byte(), reader.count()), (1, omitted, found));
    }
}

#[test]
fn a_search_finds_all_letters_of_a_text_with_padding() {
    let _guard = exclusive();
    let page = opened(r#"VStack(alignment: .leading) { Text("a needle").padding(h: 10, v: 6) }"#, vec![0]);
    for is_whole in [false, true] {
        observed(&page, &[text("findTexts"), list(&[]), flag(is_whole)]).unwrap();
        let reply = observed(&page, &[text("findGlyphs"), vec![0], int(100), list(&[])]).unwrap();
        let mut reader = Reader(&reply);
        let generation = reader.count() as i64;
        assert_eq!((reader.byte(), reader.count(), reader.count(), reader.text()), (0, 1, 0, "a needle".to_owned()));
        let reply = observed(&page, &[text("findMarks"), int(generation), list(&[int(0), int(0), int(8)]), vec![0]]).unwrap();
        let mut reader = Reader(&reply);
        assert_eq!((reader.count(), reader.count(), reader.count()), (1, 0, 1));
        let [x, y] = std::array::from_fn(|_| reader.number());
        let [left, top] = if is_whole { [10., 6.] } else { [0.; 2] };
        assert!((x - left).abs() < 1.5 && (y - top).abs() < 1.5, "{x} {y}");
    }
}

fn host_letters(shown: &str, rows: &[&[(i64, i64, f64, f64, bool)]]) -> Vec<u8> {
    let rows: Vec<_> = rows.iter().enumerate().map(|(index, row)| {
        let letters: Vec<_> = row.iter().map(|&(from, to, left, right, turned)| list(&[int(from), int(to), num(left), num(right), flag(turned)])).collect();
        let (start, end) = (row.iter().map(|g| g.0).min().unwrap(), row.iter().map(|g| g.1).max().unwrap());
        list(&[int(start), int(end), num(12. + 20. * index as f64), num(12.), num(4.), list(&letters)])
    }).collect();
    list(&[text(shown), list(&rows)])
}

#[test]
fn a_text_of_the_app_is_selected_by_the_letters_the_app_gives() {
    let _guard = exclusive();
    let shown = "a👍 אב\ncd";
    let letters = || Some(host_letters(shown, &[
        &[(0, 1, 5., 15., false), (1, 3, 15., 35., false), (3, 4, 35., 40., false), (5, 6, 40., 50., true), (4, 5, 50., 60., true)],
        &[(7, 8, 5., 15., false), (8, 9, 15., 25., false)],
    ]));
    let (mut page, [x, y, ..]) = words_page(r#"Text("a").selectable()"#);
    let mut press = |at: [f64; 2], clicks| select(&mut page, [x + at[0], y + at[1]], clicks, None, letters()).map(|taken| taken.part().to_owned());
    assert_eq!(press([16., 8.], 2).as_deref(), Some("👍"));
    assert_eq!(press([6., 8.], 2).as_deref(), Some("a"));
    assert_eq!(press([41., 8.], 2).as_deref(), Some("אב"));
    assert_eq!(press([20., 28.], 2).as_deref(), Some("cd"));
    assert_eq!(press([20., 28.], 3).as_deref(), Some("cd"));
    assert_eq!(press([2., 8.], 2), None);
    assert_eq!(press([20., 18.], 2), None);
    assert_eq!(press([6., 8.], 1).as_deref(), Some(""));
    let mut drag = |at: [f64; 2]| select(&mut page, [x + at[0], y + at[1]], DRAG, None, None).unwrap().part().to_owned();
    assert_eq!(drag([33., 8.]), "a👍");
    assert_eq!(drag([48., 8.]), "a👍 א");
    assert_eq!(drag([99., 99.]), shown);
    let grown = select(&mut page, [x + 14., y + 28.], GROW, Some(0..1), letters()).unwrap();
    assert_eq!(grown.part(), "a👍 אב\nc");
}

fn lines_at_width_30(words: &str) -> (f64, f64) {
    let page = opened(&format!(r#"VStack {{ Text("a") VStack {{ Text("{words}") }}.frame(width: 30) }}"#), vec![0]);
    let found = places(&page);
    let [[_, _, one_width, line], [_, _, width, height]] = [found[0], found[1]];
    assert!(line > 0. && one_width > 0.);
    assert_eq!(asked_texts(), 0);
    (width, height / line)
}

#[test]
fn an_arabic_word_wider_than_its_room_is_broken_inside() {
    let _guard = exclusive();
    let (width, lines) = lines_at_width_30("فسيكفيكهموالمستضعفينوالاستقلالية");
    assert!(width <= 30. && lines >= 3., "{width} {lines}");
}

#[test]
fn a_line_break_among_joined_emoji_keeps_each_of_them_whole() {
    let _guard = exclusive();
    let family = "👨\u{200d}👩\u{200d}👧\u{200d}👦";
    let (_, one) = lines_at_width_30(family);
    let (width, lines) = lines_at_width_30(&family.repeat(6));
    assert!(one < 2., "{one}");
    assert!(width <= 30. && lines > 2. && lines < 7., "{width} {lines}");
}

#[test]
fn mixed_directions_take_the_size_of_their_lines() {
    let _guard = exclusive();
    let (width, lines) = lines_at_width_30("שלום hello עולם world مرحبا 2026");
    assert!(width <= 30. && lines >= 5., "{width} {lines}");
}

#[test]
fn texts_are_measured_again_when_the_fonts_or_the_scale_of_their_page_change() {
    let _guard = exclusive();
    let source = r#"VStack(alignment: .leading) {
        Text("A title of the page").font(.label)
        Text("A title of the page").font(size: 21, weight: .bold)
        Text("A title of the page").font(size: 40, weight: .bold)
    }"#;
    let mut page = opened(source, fonts(21., "Own"));
    let sizes = |page: &Page| places(page).iter().map(|[_, _, width, height]| [*width, *height]).collect::<Vec<_>>();
    let first = sizes(&page);
    assert_eq!(first[0], first[1]);
    assert_ne!(first[1], first[2]);
    for (now, size, same) in [(1., 40., 2), (1.5, 21., 1)] {
        letters::wear(&mut page, fonts(size, "Own"));
        page.frame(now);
        let found = sizes(&page);
        assert_eq!(found[1..], first[1..]);
        assert_eq!(found[0], found[same], "{size}");
    }
    page.scale = 2.;
    page.frame(2.);
    letters::wear(&mut page, fonts(40., "Own"));
    page.frame(2.5);
    let found = sizes(&page);
    assert_eq!(found[0], found[2]);
    assert_eq!(asked_texts(), 0);
}

#[cfg(target_os = "linux")]
#[test]
fn a_new_font_replaces_only_the_measurements_using_its_letters() {
    let _guard = exclusive();
    engine::install_bundled();
    let source = r#"VStack(alignment: .leading) { Text("ԱԱԱԱ") Text("ԲԲԲԲ") }"#;
    let mut page = opened(source, vec![0]);
    let first = places(&page);
    engine::install_with_system_fonts();
    let expected = places(&opened(source, vec![0]));
    assert_ne!(first[0][2], expected[0][2]);
    assert_ne!(first[1][2], expected[1][2]);
    for (i, letter) in ["Ա", "Բ"].into_iter().enumerate() {
        crate::desktop::fonts::tell(&[letter.to_owned()]);
        page.observe(&[text("staleText"), list(&[])]);
        page.frame(1. + i as f64);
        let found = places(&page);
        assert_eq!(found[0][2], expected[0][2]);
        assert_eq!(found[1][2], if i == 0 { first[1][2] } else { expected[1][2] });
    }
    assert_eq!(asked_texts(), 0);
}

#[cfg(target_os = "linux")]
struct Random(u64);

#[cfg(target_os = "linux")]
impl Random {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut value = self.0;
        value = (value ^ value >> 30).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        value = (value ^ value >> 27).wrapping_mul(0x94d0_49bb_1331_11eb);
        value ^ value >> 31
    }

    fn below(&mut self, bound: usize) -> usize {
        (u128::from(self.next()) * bound as u128 >> 64) as usize
    }
}

#[cfg(target_os = "linux")]
fn streamed(source: &str, steps: &[[(&str, Vec<u8>); 3]]) {
    let _guard = exclusive();
    let show = |page: &mut Page, step: usize| {
        for (name, value) in &steps[step] {
            page.send(&[int(0), int(page.slot(name)), value.clone()]);
        }
        page.frame(1. + step as f64);
        places(page)
    };
    let fresh = (0..steps.len()).map(|step| {
        engine::install_bundled();
        show(&mut opened(source, vec![0]), step)
    });
    let fresh = fresh.collect::<Vec<_>>();
    engine::install_bundled();
    let mut page = opened(source, vec![0]);
    for (step, fresh) in fresh.iter().enumerate() {
        assert!(fresh[0][3] > 0.);
        assert_eq!(&show(&mut page, step), fresh, "step {step}");
    }
    assert_eq!(asked_texts(), 0);
}

#[cfg(target_os = "linux")]
#[test]
fn a_streamed_text_is_placed_like_a_new_one_at_every_step() {
    let letters = [
        "a", "word ", " ", "1", "-", "\u{301}", "\r", "\n", "\u{1f468}", "\u{200d}", "\u{1f469}", "\u{1f1fa}", "\u{1f1e6}", "\u{1100}", "\u{1161}",
        "\u{5e9}\u{5dc}", "\u{644}", "\u{663}", "\u{65e5}", "ffi", "AV",
    ];
    let (mut random, mut spans) = (Random(11), Vec::<(String, bool, bool, f64)>::new());
    let steps = (0..400).map(|step| {
        if spans.is_empty() || random.below(6) == 0 {
            let is_bold = random.next() >> 17 & 1 != 0;
            spans.push((String::new(), is_bold, random.next() as u32 >> 31 != 0, if step % 7 == 0 { 0.5 } else { 0. }));
        }
        spans.last_mut().unwrap().0 += letters[random.below(letters.len())];
        if step % 90 == 89 {
            spans.drain(..spans.len() / 2);
        }
        let runs = spans.iter().map(|(words, bold, italic, kern)| list(&[text(words), flag(*bold), flag(*italic), num(*kern)]));
        [
            ("runs", list(&runs.collect::<Vec<_>>())),
            ("room", int(if step % 50 == 0 { 90 } else { 160 })),
            ("limit", int(if step % 11 == 0 { 2 } else { 100 })),
        ]
    });
    streamed(
        r#"state runs = []
        state room = 160
        state limit = 100
        HStack {
            Text(spans: map(runs, r => ["text": r[0], "weight": r[1] ? "bold" : "regular", "italic": r[2], "kern": r[3]])).font(size: 14).lineLimit(limit)
        }.frame(width: room)"#,
        &steps.collect::<Vec<_>>(),
    );
}

#[cfg(target_os = "linux")]
#[test]
fn a_streamed_text_of_many_scripts_and_styles_is_placed_like_a_new_one() {
    let chunks = [
        "Alpha beta gamma delta ", "привет мир длинный текст ", "مرحبا بالعالم عندما نلتقي ", "日本語のテキスト確認 ",
        "🎉👍🏽 streaming token ", "code_identifier_value ", "highlighted phrase words ",
    ];
    let steps = (1..=36).map(|count| {
        let runs = (0..count).map(|step| list(&[text(chunks[step % 7]), int(step as i64 % 7)]));
        [("runs", list(&runs.collect::<Vec<_>>())), ("room", int(356)), ("limit", int(100))]
    });
    streamed(
        r#"let styles = [["weight": "regular"], ["weight": "semibold"], ["italic": true], ["code": true], ["link": "https://example.com"], ["strike": true], ["background": "accent@0.15"]]
        state runs = []
        state room = 356
        state limit = 100
        HStack {
            Text(spans: map(runs, r => [...styles[r[1]], "text": r[0]])).font(size: 14).lineLimit(limit).markdown(.rich)
        }.frame(width: room)"#,
        &steps.collect::<Vec<_>>(),
    );
}

#[test]
fn a_look_at_a_link_gives_its_frame_on_the_line_and_selects_nothing() {
    let _guard = exclusive();
    let source = r#"Text("see [one two three four five](https://example.com)").markdown().selectable().onLink { }"#;
    for lines in [1., 2.] {
        let (mut page, [x, y, width, height]) = words_page(&if lines == 1. { source.to_owned() } else { format!("{source}.frame(width: 120)") });
        page.flags |= 1 << 25;
        page.request(&[text("render"), page.surface(), list(&[])]);
        let row = height / lines;
        // "see one two three four five": the link is every letter from the fifth on.
        let breaks: &[usize] = if lines == 1. { &[0, 27] } else { &[0, 12, 27] };
        assert_eq!(breaks.len() - 1, lines as usize);
        let rows: Vec<_> = breaks.windows(2).enumerate().map(|(index, ends)| {
            let places: Vec<_> = (0..=ends[1] - ends[0]).map(|letter| num(letter as f64 * 5.)).collect();
            list(&[int(ends[0] as i64), num(index as f64 * row), num(row), list(&places)])
        }).collect();
        let link = list(&[int(4), int(23), text("https://example.com")]);
        *LINKED.lock().unwrap() = Some([list(&rows), list(&[flag(false), text("see one two three four five"), list(&[link])])]);
        let mut look = |at: [f64; 2]| {
            let ask = list(&[text("textMenuAt"), num(at[0]), num(at[1]), flag(true)]);
            let answer = loom_bridge::loom_page_observe(page.id, [&b"LPI1"[..], &ask].concat().as_ptr(), 4 + ask.len());
            (answer.state == 0).then(|| {
                let reply = read(answer);
                let mut reader = Reader(&reply);
                let target = reader.text();
                let frame: Vec<f64> = reader.0.chunks(8).map(|part| f64::from_le_bytes(part.try_into().unwrap())).collect();
                (target, <[f64; 4]>::try_from(frame).unwrap())
            })
        };
        let (target, [left, top, wide, high]) = look([x + 40., y + row / 2.]).unwrap();
        assert_eq!(target, "https://example.com");
        assert!(left > x && left < x + 40. && left + wide <= x + width + 0.5, "{left} {wide}");
        assert!(top < y + row / 2. && top + high > y + row / 2. && high < row * 1.5, "{top} {high}");
        if lines == 2. {
            let (_, [next, below, ..]) = look([x + 10., y + row * 1.5]).unwrap();
            assert!(next < left && below > top, "{next} {below}");
        }
        let copy = list(&[text("selectionCopy")]);
        assert_ne!(loom_bridge::loom_page_observe(page.id, [&b"LPI1"[..], &copy].concat().as_ptr(), 4 + copy.len()).state, 0);
    }
}

#[test]
fn looking_up_a_never_link_keeps_the_selection_in_another_text() {
    let _guard = exclusive();
    let mut page = opened(
        r#"VStack(alignment: .leading) {
        Text("keep this").selectable("page")
        Text("[open](https://example.com)").markdown().selectable("never").onLink { }
    }"#,
        vec![0],
    );
    page.flags |= 1 << 25;
    page.request(&[text("render"), page.surface(), list(&[])]);
    let [[x, y, _, h], [left, top, width, height]]: [[f64; 4]; 2] =
        places(&page).try_into().unwrap();
    assert_eq!(clicked(&mut page, [x + 2., y + h / 2.], 2), "keep");
    let ink = crate::desktop::text::loom_ink_begin();
    let [first, second]: [u32; 2] = loom_bridge::with_page_snapshot(page.id, |snapshot| {
        snapshot
            .session
            .instances()
            .iter()
            .enumerate()
            .filter(|(_, item)| item.kind == loom_render::Kind::Text as u8)
            .map(|(index, _)| index as u32)
            .collect::<Vec<_>>()
            .try_into()
            .unwrap()
    })
    .unwrap();
    let [keep, shown] = loom_bridge::with_page(page.id, |live| {
        let mut reader = DesktopMeasurer::new(1.);
        [first, second].map(|index| live.shown_text(index, &mut reader).unwrap().unwrap())
    })
    .unwrap();
    if ink {
        crate::desktop::text::loom_ink_end();
    }
    assert_eq!(keep.text, "keep this");
    let glyph = keep.letters[1].frame;
    let at = [
        x + glyph.x + glyph.width / 2.,
        y + glyph.y + glyph.height / 2.,
    ];
    assert_eq!(clicked(&mut page, at, 2), "keep");
    let selection =
        || loom_bridge::ask_page(page.id, &[loom_bridge::Input::Text("selectionCopy")]).unwrap();
    let before = selection();
    assert_eq!(Reader(&before).text(), "keep");
    assert_eq!(shown.text, "open");
    let mut places: Vec<_> = shown
        .letters
        .iter()
        .map(|letter| num(letter.frame.x))
        .collect();
    let last = shown.letters.last().unwrap().frame;
    let end = last.x + last.width;
    places.push(num(end));
    let row = list(&[int(0), num(0.), num(height), list(&places)]);
    let link = list(&[int(0), int(4), text("https://example.com")]);
    *LINKED.lock().unwrap() = Some([
        list(&[row]),
        list(&[flag(false), text("open"), list(&[link])]),
    ]);
    let glyph = shown.letters[1].frame;
    let hit = [
        loom_bridge::Input::Text("textMenuAt"),
        loom_bridge::Input::Double(left + glyph.x + glyph.width / 2.),
        loom_bridge::Input::Double(top + glyph.y + glyph.height / 2.),
        loom_bridge::Input::Bool(true),
    ];
    let center = [
        loom_bridge::Input::Text("textMenuAt"),
        loom_bridge::Input::Double(left + width / 2.),
        loom_bridge::Input::Double(top + height / 2.),
        loom_bridge::Input::Bool(true),
    ];
    let centered = loom_bridge::ask_page(page.id, &center);
    let menu = loom_bridge::ask_page(page.id, &hit[..3]);
    let reply = loom_bridge::ask_page(page.id, &hit);
    *LINKED.lock().unwrap() = None;
    assert!(menu.is_none());
    assert_eq!(reply, centered);
    let reply = reply.unwrap();
    let mut reader = Reader(&reply);
    assert_eq!(reader.text(), "https://example.com");
    let frame: Vec<_> = reader
        .0
        .chunks_exact(8)
        .map(|part| f64::from_le_bytes(part.try_into().unwrap()))
        .collect();
    let start = shown.letters.first().unwrap().frame.x;
    assert_eq!(frame, [left + start, top, end - start, height]);
    assert_eq!(selection(), before);
}

#[path = "hosted_indent_tests.rs"]
mod indent_tests;
