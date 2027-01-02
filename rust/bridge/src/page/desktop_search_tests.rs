use super::*;
use crate::page::{frame, stage::Reply};


const TEXT: [f64; 2] = [100., 15.];
const BUTTON: [f64; 2] = [282., 15.];
const UNBOUND: &str = r#"VStack { SearchField("Search").onChange { emit("change", newValue) } }"#;

fn bound(query: &str, options: &str) -> String {
    chrome(query, options, true)
}

fn chrome(query: &str, options: &str, chrome: bool) -> String {
    format!("state query = \"{query}\"\non read() {{ emit(\"query\", query) }}\nVStack {{ SearchField(\"Search\", text: $query, chrome: {chrome}){options} }}")
}

struct Screen {
    id: u64,
    now: f64,
    size: [i64; 2],
    events: Vec<String>,
}

impl Screen {
    fn open(source: &str) -> Self {
        Self::sized(source, [300, 30])
    }

    fn sized(source: &str, size: [i64; 2]) -> Self {
        install_field_host();
        let mut screen = Self { id: hosted(source), now: 0., size, events: Vec::new() };
        screen.frame();
        screen
    }

    fn search(source: &str) -> Self {
        let mut screen = Self::open(source);
        screen.click(TEXT);
        screen
    }

    fn surface(&self) -> [Input<'static>; 8] {
        use Input::{Double, Int, Null};
        [Int(self.size[0]), Int(self.size[1]), Double(self.now), Int(1), Int(1), Int(8), Null, Int(1)]
    }

    fn send(&mut self, event: &[Input<'_>]) -> u8 {
        self.send_at([0., 0.], event)
    }

    fn send_at(&mut self, [x, y]: [f64; 2], event: &[Input<'_>]) -> u8 {
        use Input::{Bool, Double, Int, List};
        let surface = self.surface();
        let at = [Double(x), Double(y), Int(0), Bool(true)];
        let packet = written(&[List(&surface), List(&[]), List(&at), List(&[List(event)])]);
        let answer = dispatch(self.id, Some(&[b"LPI1", packet.as_slice()].concat()));
        assert_eq!(answer.state, crate::DONE, "{event:?}");
        let data = find::<Vec<u8>>(answer.id).unwrap().to_vec();
        assert!(crate::free(answer.id));
        let (body, start) = data.split_last_chunk().unwrap();
        self.events.extend(Reply(&body[u32::from_le_bytes(*start) as usize..]).emitted());
        data[4]
    }

    fn hear(&mut self) {
        let heard = crate::find::<PageHandle>(self.id).unwrap().lock().unwrap().as_mut().map(|live| {
            let mut list = frame::Writer(Vec::new());
            let session = live.page.snapshot().unwrap().session;
            let count = frame::effect_list(&mut list, session, true, |_| false).unwrap();
            let words = |values: &[u32]| values.iter().flat_map(|word| word.to_le_bytes()).collect::<Vec<_>>();
            let packet = [words(&[0]), 0f64.to_le_bytes().to_vec(), words(&[0, count as u32]), list.0].concat();
            Reply(&packet).emitted()
        });
        self.events.extend(heard.unwrap());
    }

    fn frame(&mut self) {
        requested(self.id, &[Input::Text("render"), Input::List(&self.surface()), Input::List(&[])]);
        self.hear();
    }

    fn frame_at(&mut self, time: f64) {
        self.now = time;
        self.frame();
    }

    fn set(&mut self, slot: i64, value: Input<'_>) {
        use Input::{Int, List, Text};
        requested(self.id, &[Text("send"), Input::Double(self.now), List(&[Int(crate::page::commands::SET), Int(slot), value])]);
        self.hear();
    }

    fn down(&mut self, at @ [x, y]: [f64; 2]) {
        use Input::{Bool, Double, Int, Null};
        self.send_at(at, &[Int(0), Double(x), Double(y), Int(1)]);
        let place = [Int(16), Null, Double(x), Double(y), Int(1), Bool(false)];
        let flags = self.send_at(at, &place);
        if flags & 1 != 0 { return }
        let Some((field, way, [left, top])) = self.field_at(at) else { return };
        let local = [Input::Text("searchState"), Input::List(&way), Double(x - left), Double(y - top)];
        if crate::page::queries::query(self.id, &local) == Some(vec![1]) { return }
        if self.send_at(at, &[Int(16), Int(field), Int(0)]) & 1 != 0 {
            self.send_at(at, &[Int(19)]);
            self.send_at(at, &place);
        }
    }

    fn field_at(&self, [x, y]: [f64; 2]) -> Option<(i64, Vec<Input<'static>>, [f64; 2])> {
        use Input::{Int, Null};
        use loom_runtime::layout::tree::Kind;
        crate::with_page_snapshot(self.id, |s| {
            let items = s.session.instances();
            items.iter().enumerate().find_map(|(at, item)| {
                if ![Kind::TextField, Kind::SearchField].map(|kind| kind as u8).contains(&item.kind) { return None; }
                let frame = s.layout.shifted_frame(s.layout.element(at)?);
                let inside = x >= frame.x && x < frame.x + frame.width && y >= frame.y && y < frame.y + frame.height;
                let parent = &items[item.parent? as usize];
                let way = [parent, item].iter().flat_map(|step| [Int(step.node.0.into()), Int(0), Null]).collect();
                inside.then_some((item.identity.0 as i64, way, [frame.x, frame.y]))
            })
        }).unwrap()
    }

    fn up(&mut self, at @ [x, y]: [f64; 2]) {
        use Input::{Bool, Double, Int, Null};
        self.send_at(at, &[Int(1), Double(x), Double(y), Null, Bool(false), Int(1)]);
    }

    fn click_released(&mut self, down: [f64; 2], up: [f64; 2]) {
        self.down(down);
        self.up(up);
        self.frame_at(self.now + 1.);
    }

    fn click(&mut self, at: [f64; 2]) {
        self.click_released(at, at);
    }

    fn write(&mut self, text: &str) {
        self.send(&[Input::Int(12), Input::Text(text)]);
    }

    fn typed(&mut self, text: &str) {
        for letter in text.chars() {
            self.write(letter.encode_utf8(&mut [0; 4]));
            self.frame();
        }
    }

    fn key(&mut self, name: Input<'_>) {
        self.send(&[Input::Int(11), name, Input::Null, Input::Int(0)]);
    }

    fn escape(&mut self) {
        self.key(Input::Text("escape"));
    }

    fn focus(&mut self, name: &str) -> bool {
        let taken = self.send(&[Input::Int(16), Input::Text(name), Input::Int(0)]) & 1 != 0;
        self.send(&[Input::Int(19)]);
        taken
    }

    fn unfocus(&mut self) {
        self.send(&[Input::Int(16), Input::Int(-1)]);
    }

    fn query(&self, at: i64) -> String {
        slot(self.id, at)
    }

    fn editing(&self) -> bool {
        self.focused_text().is_some()
    }

    fn focused_text(&self) -> Option<String> {
        crate::with_page_snapshot(self.id, |s| s.layout.focused_field().map(|(_, field)| field.edit.text().to_owned())).unwrap()
    }

    fn page<T>(&self, work: impl FnOnce(&mut crate::page::LivePage) -> T) -> T {
        work(crate::find::<PageHandle>(self.id).unwrap().lock().unwrap().as_mut().unwrap())
    }

    fn rows(&self) -> Vec<Vec<String>> {
        told(self.id, false).unwrap()
    }

    fn value(&self) -> String {
        self.rows()[0][13].clone()
    }

    fn presses(&self) -> bool {
        self.rows()[0][3].strip_prefix("Int(").unwrap().strip_suffix(')').unwrap().parse::<u32>().unwrap() & 1 << 5 != 0
    }

    fn focused_values(&self) -> Vec<String> {
        self.rows().into_iter().filter(|row| row.get(16).is_some_and(|focused| focused == "Bool(true)")).map(|row| row[13].clone()).collect()
    }

    fn action(&self) -> impl Fn(i64, &str) + use<> {
        let id = self.id;
        let identity: i64 = self.rows()[0][0].strip_prefix("Int(").unwrap().strip_suffix(')').unwrap().parse().unwrap();
        let revision = crate::with_page_snapshot(id, |s| s.revision).unwrap();
        move |request, given| {
            use Input::{Bool, Int, Null, Text};
            let data = written(&[Int(identity), Bool(false), Int(request), Null, Text(given), Int(0), Int(0), Int(300), Int(30), Int(0)]);
            let answer = accessibility_action(id, revision, 0, 14, Some(&[b"LPI1", data.as_slice()].concat()));
            if answer.state == crate::DONE { assert!(crate::free(answer.id)); }
        }
    }

    fn perform(&mut self, action: &impl Fn(i64, &str), request: i64, given: &str) {
        action(request, given);
        self.hear();
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        crate::free(self.id);
    }
}

fn spoken(text: &str) -> String {
    format!("{:?}", Input::Text(text))
}

#[test]
fn spaces_around_the_query_stay_out_of_the_value() {
    let mut screen = Screen::search(UNBOUND);
    screen.typed(" new york ");
    assert_eq!(screen.events, ["n", "ne", "new", "new y", "new yo", "new yor", "new york"].map(|value| format!("change {value}")));
    assert_eq!(screen.value(), spoken("new york "));
}

#[test]
fn a_bound_query_keeps_the_space_being_typed() {
    let mut screen = Screen::search(&bound("", ""));
    screen.typed("new ");
    assert_eq!(screen.query(0), "new");
    screen.typed("york");
    assert_eq!(screen.query(0), "new york");
}

#[test]
fn returning_to_search_keeps_the_space_before_the_next_word() {
    let mut screen = Screen::search(&bound("", r#".id("search")"#));
    screen.typed("new ");
    screen.unfocus();
    screen.frame();
    assert_eq!(screen.value(), spoken("new "));
    assert_eq!(screen.query(0), "new");
    assert!(screen.focus("search"));
    screen.write("york");
    assert_eq!(screen.query(0), "new york");
}

#[test]
fn a_replacement_while_away_wins_over_the_draft() {
    let mut screen = Screen::search(&bound("", r#".id("search")"#));
    screen.typed("new ");
    screen.unfocus();
    screen.set(0, Input::Text("other"));
    screen.frame();
    assert!(screen.focus("search"));
    assert_eq!(screen.value(), spoken("other"));
}

#[test]
fn unbound_search_resumes_without_reporting_the_same_edit_again() {
    let mut screen = Screen::search(UNBOUND);
    screen.write("hello");
    screen.unfocus();
    screen.frame();
    screen.click(TEXT);
    assert_eq!(screen.value(), spoken("hello"));
    assert_eq!(screen.events, ["change hello"]);
    screen.unfocus();
    screen.click(BUTTON);
    assert_eq!(screen.events, ["change hello", "change "]);
    assert_eq!(screen.value(), spoken(""));
}

#[test]
fn escape_clears_the_query_and_ends_the_search() {
    let mut screen = Screen::search(UNBOUND);
    screen.typed("a");
    screen.escape();
    assert_eq!(screen.events, ["change a", "change "]);
    assert!(!screen.editing());
    screen.click(TEXT);
    screen.escape();
    assert_eq!(screen.events, ["change a", "change "]);
    assert!(!screen.editing());
}

#[test]
fn escape_keeps_the_text_of_other_fields() {
    let mut screen = Screen::open(r#"VStack { TextField("Name").onChange { emit("change", newValue) } }"#);
    screen.click([150., 15.]);
    screen.typed("a ");
    screen.escape();
    assert_eq!(screen.events, ["change a", "change a "]);
    assert!(!screen.editing());
}

#[test]
fn accessibility_press_opens_search_without_submitting_it() {
    let mut screen = Screen::open(&bound("", r#".onTap { emit("submit") }"#));
    assert!(screen.presses());
    let idle = screen.action();
    screen.perform(&idle, 0, "");
    assert_eq!(screen.focused_values(), [spoken("")]);
    assert!(!screen.presses());
    assert!(screen.events.is_empty());
    screen.key(Input::Int(36));
    assert_eq!(screen.events, ["submit"]);
}

#[test]
fn accessibility_cannot_press_a_field_that_became_disabled() {
    let mut screen = Screen::open(&format!("state locked = false\n{}", bound("", r#".disabled(locked).onTap { emit("submit") }"#)));
    let idle = screen.action();
    screen.set(0, Input::Bool(true));
    screen.frame();
    assert!(!screen.presses());
    screen.perform(&idle, 0, "");
    assert!(!screen.editing());
    assert!(screen.events.is_empty());
}

#[test]
fn the_clear_button_empties_the_query_then_ends_the_search() {
    let mut screen = Screen::open(UNBOUND);
    screen.click(BUTTON);
    assert!(screen.editing());
    screen.typed("a");
    screen.click_released(BUTTON, TEXT);
    screen.click_released(TEXT, BUTTON);
    assert_eq!(screen.events, ["change a"]);
    screen.click(BUTTON);
    assert_eq!(screen.events, ["change a", "change "]);
    assert!(screen.editing());
    screen.click(BUTTON);
    assert_eq!(screen.events, ["change a", "change "]);
    assert!(!screen.editing());
}

#[test]
fn the_clear_button_leaves_an_idle_field_idle() {
    let mut screen = Screen::open(&bound("cat", ""));
    screen.click(BUTTON);
    assert_eq!(screen.query(0), "");
    assert!(!screen.editing());
}

#[test]
fn leaving_a_nonempty_search_gives_up_only_the_keyboard() {
    let mut screen = Screen::search(&bound("cat", r#".id("search").onFocus { emit("focus", focused, responder, focusedField) }"#));
    screen.unfocus();
    screen.frame();
    assert!(!screen.editing());
    assert!(screen.focused_values().is_empty());
    assert_eq!(screen.events, ["focus true true search", "focus true false "]);
    screen.click([18., 15.]);
    assert!(screen.editing());
    assert_eq!(screen.events.last().unwrap(), "focus true true search");
    screen.escape();
    assert_eq!(screen.events.last().unwrap(), "focus false false ");
}

#[test]
fn clearing_the_binding_closes_only_the_search_without_a_responder() {
    let mut screen = Screen::open(r#"
        state query = "cat"
        VStack {
            SearchField("First", text: $query).id("a").onFocus { emit("a", focused, responder) }
            SearchField("Second", text: $query).id("b").onFocus { emit("b", focused, responder) }
        }
    "#);
    assert!(screen.focus("a"));
    screen.send(&[Input::Int(5), Input::Bool(true)]);
    screen.send(&[Input::Int(19)]);
    assert_eq!(screen.events, ["a true true", "a true false", "b true true"]);
    screen.set(0, Input::Text(""));
    screen.frame_at(0.);
    screen.frame_at(1.);
    assert_eq!(screen.events, ["a true true", "a true false", "b true true", "a false false"]);
    let (focused, second) = screen.page(|live| {
        let at = live.page.named_instance("b").unwrap() as usize;
        (live.page.focused_identity(), live.page.session().instances()[at].identity)
    });
    assert_eq!(focused, Some(second));
    assert_eq!(screen.focused_values(), [spoken("")]);
}

#[test]
fn clearing_the_query_while_leaving_closes_the_search_at_once() {
    use Input::{Int, List, Text};
    for ends_editing in [true, false] {
        let mut screen = Screen::search(&format!("on leave() {{ query = \"\" }}\n{}", bound("cat", r#".onFocus { emit("focus", focused, responder) }"#)));
        screen.events.clear();
        requested(screen.id, &[Text("send"), Input::Double(screen.now), List(&[Int(crate::page::commands::HANDLE), Text("leave"), List(&[])])]);
        screen.hear();
        if ends_editing {
            screen.frame();
        }
        screen.unfocus();
        screen.frame();
        assert_eq!(screen.events, ["focus false false"], "{ends_editing}");
        assert_eq!(screen.value(), spoken(""), "{ends_editing}");
    }
}

#[test]
fn the_text_left_in_a_row_stays_in_that_row() {
    let mut screen = Screen::search(r#"ScrollView { List(spacing: 0) { for row in range(200) key row { SearchField("Search").frame(height: 30).accessibilityLabel(str(row)).onChange { emit("change", row, newValue) } } } }"#);
    screen.write("cat");
    screen.unfocus();
    screen.frame();
    let searches = |screen: &Screen| screen.rows().into_iter().filter(|row| row[12].starts_with("Text(\"") && row[12] != spoken("")).collect::<Vec<_>>();
    assert_eq!(searches(&screen)[0][13], spoken("cat"));
    for turn in 1..=150 {
        use Input::{Bool, Double, Int};
        let [x, y] = TEXT;
        screen.send_at(TEXT, &[Int(3), Double(x), Double(y), Double(0.), Double(-20.), Int(0), Int(0), Bool(true), Int(0), Bool(true)]);
        screen.frame_at(f64::from(turn));
        for row in searches(&screen) {
            assert_eq!(row[13], spoken(if row[12] == spoken("0") { "cat" } else { "" }), "turn {turn} row {}", row[12]);
        }
    }
    assert_eq!(wheel_scrolls(screen.id)[0][1], 3000.);
}

#[test]
fn a_secure_search_keeps_no_draft() {
    let mut screen = Screen::search(&bound("", r#".secure().id("search").onFocus { emit("focus", focused, responder) }"#));
    screen.typed("pin ");
    screen.unfocus();
    screen.frame();
    let kept = crate::with_page_snapshot(screen.id, |s| {
        let at = s.layout.unique_instance(s.session, "search", None).unwrap()[0].unwrap();
        s.layout.content(s.session, at).unwrap().0
    }).unwrap();
    assert_eq!(kept, "pin");
    assert_eq!(screen.events.last().unwrap(), "focus true false");
}

#[test]
fn a_disabled_field_keeps_its_query() {
    let mut screen = Screen::open(&bound("cat", ".disabled(true)"));
    screen.click(BUTTON);
    assert_eq!(screen.query(0), "cat");
}

#[test]
fn disabling_search_cancels_a_press_even_if_reenabled_before_release() {
    let mut screen = Screen::open(&format!("state locked = false\n{}", bound("cat", ".disabled(locked)")));
    screen.down(BUTTON);
    for locked in [true, false] {
        screen.set(0, Input::Bool(locked));
        screen.frame();
    }
    screen.up(BUTTON);
    assert_eq!(screen.query(1), "cat");
    screen.click(BUTTON);
    assert_eq!(screen.query(1), "");
}

#[test]
fn the_trailing_padding_clears_a_field_without_chrome() {
    let mut screen = Screen::open(&chrome("cat", ".padding(trailing: 50)", false));
    screen.click([260., 15.]);
    assert_eq!(screen.query(0), "");
}

#[test]
fn clear_after_blur_empties_then_closes_without_taking_the_keyboard() {
    for loading in [false, true] {
        let mut screen = Screen::open(&bound("cat", &format!(r#".id("search").loading({loading}).onFocus {{ emit("focus", focused, responder) }}"#)));
        screen.click(TEXT);
        screen.unfocus();
        screen.frame();
        if loading {
            screen.click([271., 4.]);
            assert_eq!(screen.query(0), "cat");
            screen.unfocus();
        }
        screen.events.clear();
        for stays_open in [true, false] {
            screen.click(BUTTON);
            assert!(!screen.editing());
            if stays_open {
                assert!(screen.events.is_empty(), "{loading} {:?}", screen.events);
                assert_eq!(screen.query(0), "");
            } else {
                assert_eq!(screen.events.last().unwrap(), "focus false false");
            }
        }
    }
}

#[test]
fn clicking_the_spinner_cancels_the_search() {
    let mut screen = Screen::search(&bound("cat", ".loading(true)"));
    assert!(screen.editing());
    screen.click(BUTTON);
    assert_eq!(screen.query(0), "");
    assert!(screen.editing());
    screen.click(BUTTON);
    assert!(!screen.editing());
}

#[test]
fn a_leading_blank_or_a_newline_is_refused() {
    let mut screen = Screen::search(UNBOUND);
    screen.typed(" ");
    screen.write("\n");
    screen.typed("a");
    screen.write("\n");
    assert_eq!(screen.events, ["change a"]);
    assert_eq!(screen.value(), spoken("a"));
}

#[test]
fn accessibility_separates_search_terms_and_keeps_the_final_space_in_the_editor() {
    let mut screen = Screen::open(&bound("old", ""));
    let node = screen.action();
    screen.perform(&node, 5, "pass\r\ncode\n");
    assert_eq!(screen.value(), spoken("pass code "));
    assert_eq!(screen.query(0), "pass code");
}

#[test]
fn each_pasted_line_break_leaves_one_space_in_search() {
    use Input::{Int, Text};
    let mut screen = Screen::search(&bound("", ""));
    screen.send(&[Int(13), Text("one\r\ntwo\n\nthree\n")]);
    assert_eq!(screen.focused_text().unwrap(), "one two  three ");
    screen.send(&[Int(18), Int(0), Int(15)]);
    screen.send(&[Int(13), Text("four\n\nfive\n")]);
    assert_eq!(screen.focused_text().unwrap(), "four  five ");
    assert_eq!(screen.query(0), "four  five");
}

fn stored(id: u64, at: i64) -> Vec<u8> {
    requested(id, &[Input::Text("read"), Input::Int(at)])
}

fn encoded(tag: u8, bytes: &[u8]) -> Vec<u8> {
    [&[tag][..], &(bytes.len() as u32).to_le_bytes(), bytes].concat()
}

fn encoded_list(items: &[Vec<u8>]) -> Vec<u8> {
    [&[6][..], &(items.len() as u32).to_le_bytes(), &items.concat()].concat()
}

#[test]
fn an_open_search_and_the_one_with_the_keyboard_are_told_apart() {
    let mut screen = Screen::sized(r#"
        state query = ""
        state other = "old"
        state events = []
        VStack {
            SearchField("Find", text: $query).id("search").onFocus { events = events + [[focused, responder]] }
            SearchField("Other", text: $other).id("other")
        }
        "#, [260, 140]);
    let events = |expected: &[[bool; 2]]| encoded_list(&expected.iter().map(|pair| encoded_list(&pair.map(|on| vec![1 + u8::from(on)]))).collect::<Vec<_>>());
    let keyboard = |screen: &Screen| screen.page(|live| live.page.focused_identity() == Some(live.page.session().instances()[live.page.named_instance("other").unwrap() as usize].identity));
    assert!(screen.focus("search"));
    screen.frame();
    assert_eq!(stored(screen.id, 2), events(&[[true, true]]));
    screen.write("new ");
    assert_eq!(screen.query(0), "new");
    assert_eq!(screen.focused_text().unwrap(), "new ");
    screen.send(&[Input::Int(5), Input::Bool(true)]);
    screen.send(&[Input::Int(19)]);
    screen.frame();
    assert_eq!(stored(screen.id, 2), events(&[[true, true], [true, false]]));
    assert!(keyboard(&screen));
    assert_eq!(screen.focused_text().unwrap(), "old");
    screen.set(0, Input::Text(""));
    screen.frame_at(2.);
    assert_eq!(stored(screen.id, 2), events(&[[true, true], [true, false], [false, false]]));
    assert!(keyboard(&screen));
}

#[test]
fn the_draft_stays_in_a_field_without_a_binding_until_escape() {
    let mut screen = Screen::sized(r#"
        state changes = []
        VStack { SearchField("Find").id("search").onChange { changes = changes + [newValue] } }
        "#, [260, 140]);
    assert!(screen.focus("search"));
    screen.write("one ");
    screen.unfocus();
    screen.frame();
    assert!(!screen.editing());
    assert!(screen.focus("search"));
    assert_eq!(screen.focused_text().unwrap(), "one ");
    screen.write("two");
    screen.escape();
    assert!(!screen.editing());
    let changes = ["one", "one two", ""].map(|value| encoded(5, value.as_bytes()));
    assert_eq!(stored(screen.id, 0), encoded_list(&changes));
}

#[test]
fn a_query_that_the_app_changes_leaves_the_keyboard_in_the_other_field() {
    let mut screen = Screen::sized(r#"
        state query = ""
        state open = false
        VStack {
            SearchField("Find", text: $query, chrome: false).id("search").onFocus { open = focused }
            TextField("Name").id("name")
        }
        "#, [260, 140]);
    assert!(screen.focus("search"));
    screen.frame();
    assert!(screen.focus("name"));
    screen.frame();
    assert_eq!(stored(screen.id, 1), [1]);
    for (time, query) in [(2., "york"), (3., "")] {
        screen.set(0, Input::Text(query));
        screen.frame_at(time);
        assert!(screen.rows().iter().any(|row| row[12] == spoken("Find") && row[13] == spoken(query)), "{query}");
        assert!(screen.page(|live| live.page.focused_identity() == Some(live.page.session().instances()[live.page.named_instance("name").unwrap() as usize].identity)), "{query}");
    }
}
