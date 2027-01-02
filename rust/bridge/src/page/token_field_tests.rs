use super::motion_tests::test_document;
use loom_runtime::{
    access::{AccessHost, Role, tokens},
    controls::{
        Point,
        actions::Tap,
        batch::{Input as Touch, TimedInput},
        field::TextEdit,
        field_display::FieldUpdate,
        wheel::Phase,
    },
    layout::{
        box_model::Size,
        engine::TextAnswer,
        page::{TextHost, TextItem},
    },
    model::{Frame, Trust},
    page::{AccessAction, Page, Surface},
};

struct Host;

impl AccessHost for Host {}
impl TextHost for Host {
    fn text(&mut self, item: TextItem<'_>, _: f64) -> TextAnswer {
        TextAnswer { size: Size { width: item.text.len() as f64 * 8., height: 16. }, reusable: true }
    }

    fn line_size(&mut self, text: &str, _: f32, _: f32, room: Option<f64>) -> Option<Size> {
        let width = text.chars().filter(|&c| c != '\u{200b}').count() as f64 * 8.;
        Some(Size { width: width.min(room.unwrap_or(f64::MAX)), height: 16. })
    }

    fn image(&mut self, _: &str) -> Size {
        Size::default()
    }
}

const PLAIN: &str = r#"TokenField("Find", text: $query, tokens: people).id("t")"#;

fn people(count: usize, named: bool) -> String {
    let list: Vec<_> = (1..=count).map(|id| format!(r#"["id": {id}, "title": "{}"]"#, if named { format!("P{id}") } else { String::new() })).collect();
    format!("[{}]", list.join(", "))
}

fn document(field: &str, count: usize, named: bool, query: &str, below: &str) -> String {
    format!(
        r#"
        state log = ""
        state people = {}
        state query = "{query}"
        on add(id) {{ people = people + [["id": id, "title": "Added"]] }}
        VStack(spacing: 0, alignment: .leading) {{
            {field}
                .onRemove {{ log = log + "remove " + (id == nil ? "nil" : str(id)) + ";"; people = filter(people, p => p.id != id) }}
                .onChange {{ log = log + "change " + newValue + ";" }}
            {below}
            Spacer()
        }}
    "#,
        people(count, named)
    )
}

struct Screen {
    page: Page<'static>,
    surface: Surface,
    edit: TextEdit,
}

impl Screen {
    fn open(source: &str, right_to_left: bool) -> Self {
        let viewport = Size { width: 300., height: 200. };
        let surface = Surface { viewport, right_to_left, accessibility: true, now: 5., ..Surface::default() };
        let mut page = Page::open_owned(&test_document(source), Trust::App, &[], &[], surface, &mut Host).unwrap();
        page.step(&[], &[], surface, &mut Host).unwrap();
        Self { page, surface, edit: TextEdit::new("", 0, false) }
    }

    fn plain(count: usize, named: bool) -> Self {
        Self::open(&document(PLAIN, count, named, "", ""), false)
    }

    fn send(&mut self, event: Touch<'_>) {
        let input = TimedInput { time: self.surface.now, event };
        self.page.step_inputs(&[], &[input], self.surface, &mut Host, |_, _, _| Tap::default()).unwrap();
        self.page.step(&[], &[], self.surface, &mut Host).unwrap();
    }

    fn handler(&mut self, name: &str, id: i64) {
        use loom_runtime::session::{Event, Input};
        self.page.step(&[Event::Handler(name, &[Input::Int(id)])], &[], self.surface, &mut Host).unwrap();
        self.page.step(&[], &[], self.surface, &mut Host).unwrap();
    }

    fn named(&self, name: &str) -> u32 {
        self.page.named_instance(name).unwrap()
    }

    fn focus(&mut self, name: &str) {
        let field = self.named(name);
        self.send(Touch::Focus(Some(field)));
        self.tell();
    }

    fn tell(&mut self) {
        let edit = self.edit.clone();
        let view = self.page.snapshot().unwrap();
        let Some(field) = (0..view.session.instances().len() as u32).find(|&at| view.layout.active_field(at).is_some()) else { return };
        let identity = view.session.instances()[field as usize].identity;
        self.send(Touch::Field(FieldUpdate { identity, edit: &edit, key_window: true }));
    }

    fn write(&mut self, text: &str, caret: usize) {
        self.edit = TextEdit::new(text, 0, false);
        self.edit.select(caret, caret);
        self.tell();
    }

    fn press(&mut self, key: &str) {
        self.send(Touch::Key(key));
    }

    fn click_released(&mut self, [x, y]: [f64; 2], [to_x, to_y]: [f64; 2]) {
        self.send(Touch::ClickPress { point: Point { x, y }, clicks: 1 });
        self.send(Touch::Release { point: Point { x: to_x, y: to_y }, window_local: None, cancelled: false });
        self.tell();
    }

    fn click(&mut self, point: [f64; 2]) {
        self.click_released(point, point);
    }

    fn wheel(&mut self, [x, y]: [f64; 2], dy: f64, precise: bool) {
        let delta = if precise { dy } else { dy / 40. };
        let phase = if precise { Phase::Changed } else { Phase::None };
        self.send(Touch::Wheel { point: Point { x, y }, dx: 0., dy: delta, phase, momentum: Phase::None, precise, modifiers: 0, inverted: false });
    }

    fn text(&self, slot: usize) -> String {
        let session = self.page.snapshot().unwrap().session;
        session.values().text(session.state()[slot]).unwrap()
    }

    fn log(&self) -> String {
        self.text(0)
    }

    fn row(&self, role: Role, label: &str) -> u32 {
        let rows = self.page.snapshot().unwrap().access;
        rows.iter().position(|row| row.role == role && (label.is_empty() || row.label == label)).unwrap() as u32
    }

    fn told(&self) -> Vec<(String, bool)> {
        let view = self.page.snapshot().unwrap();
        let row = &view.access[self.row(Role::Tokens, "") as usize];
        tokens(view.session, view.layout, row).unwrap().items.into_iter().map(|token| (token.title, token.is_selected)).collect()
    }

    fn labels(&self) -> Vec<String> {
        self.told().into_iter().map(|token| token.0).collect()
    }

    fn selected(&self) -> Vec<String> {
        self.told().into_iter().filter(|token| token.1).map(|token| token.0).collect()
    }

    fn focused(&self) -> Vec<String> {
        let rows = self.page.snapshot().unwrap().access.iter();
        rows.filter(|row| row.focused).map(|row| row.label.clone()).collect()
    }

    fn frames(&mut self) -> Vec<Frame> {
        let row = self.row(Role::Tokens, "");
        self.page.token_frames(row, &mut Host).unwrap().unwrap().tokens
    }

    fn input(&mut self) -> Frame {
        let row = self.row(Role::Tokens, "");
        self.page.token_frames(row, &mut Host).unwrap().unwrap().input
    }

    fn body(&mut self, at: usize) -> [f64; 2] {
        let frame = self.frames()[at];
        [frame.x + 4., frame.y + frame.height / 2.]
    }

    fn clear(&mut self, at: usize) -> [f64; 2] {
        let frame = self.frames()[at];
        [frame.x + frame.width - 14.5, frame.y + frame.height / 2.]
    }

    fn act(&mut self, role: Role, label: &str, action: AccessAction) -> bool {
        let row = self.row(role, label);
        let revision = self.page.snapshot().unwrap().revision;
        let done = self.page.accessibility_action(revision, row, action, Tap::default(), &mut Host).unwrap();
        self.page.step(&[], &[], self.surface, &mut Host).unwrap();
        done
    }

    fn offset(&self, name: &str) -> f64 {
        let layout = self.page.snapshot().unwrap().layout;
        let e = layout.element(self.named(name) as usize).unwrap();
        layout.layout.tree.scroll(e).map_or(0., |scroll| scroll.offset.y)
    }

    fn bars(&self) -> usize {
        use loom_runtime::display::Step;
        let snap = self.page.snapshot().unwrap();
        let commands = snap.display.drawing().map_or(&[][..], |scene| &scene.commands);
        commands.iter().filter(|command| matches!(command.step, Step::Fill { shell, .. } if shell.radii == [shell.frame.width / 2.; 4] && shell.frame.width <= 8.)).count()
    }
}

fn top(frame: Frame) -> (f64, f64) {
    (frame.x, frame.y)
}

#[test]
fn the_field_grows_with_its_rows_up_to_four() {
    let heights = [0, 7, 8, 40].map(|count| {
        let mut screen = Screen::open(&document(PLAIN, count, false, "", r#"TextField("Below").id("below")"#), false);
        let below = screen.named("below");
        screen.page.control_frame(below).unwrap().y
    });
    assert_eq!(heights, [30., 56., 56., 108.]);
    let frames = Screen::plain(8, false).frames();
    assert_eq!(frames.iter().map(|frame| frame.x).collect::<Vec<_>>(), [5., 44., 83., 122., 161., 200., 239., 5.]);
    assert_eq!(frames.iter().map(|frame| frame.y).collect::<Vec<_>>(), [4., 4., 4., 4., 4., 4., 4., 30.]);
}

#[test]
fn long_titles_are_shortened_to_the_field() {
    let titles = ["A".to_owned(), "A longer title".to_owned(), "A long title ".repeat(20)].map(|title| format!("\"{title}\"")).join(", ");
    let field = format!("TokenField(\"Find\", text: $query, tokens: [{titles}])");
    let frames = Screen::open(&document(&field, 3, true, "", ""), false).frames();
    assert!(frames[0].width < frames[1].width && frames[1].width < frames[2].width, "{frames:?}");
    assert!(frames.iter().all(|frame| frame.height == 22.), "{frames:?}");
    assert_eq!(frames[2].y, 30.);
    assert!(frames[2].width > 200. && frames[2].x + frames[2].width <= 295., "{frames:?}");
}

#[test]
fn padding_wider_than_the_field_keeps_its_layout() {
    let field = format!("{PLAIN}.padding(20).frame(width: 20)");
    let screen = Screen::open(&document(&field, 3, true, "", ""), false);
    let at = screen.named("t");
    let identity = screen.page.snapshot().unwrap().session.instances()[at as usize].identity;
    let layout = screen.page.snapshot().unwrap().layout;
    let e = layout.element(at as usize).unwrap();
    assert!(layout.layout.tree.n(e).frame.width < 40.);
    assert_eq!([1, 2, 3].map(|id| layout.token_rect(identity, id).map(|frame| frame.y)), [Some(24.), Some(50.), Some(76.)]);
}

#[test]
fn tokens_mirror_in_a_right_to_left_window() {
    let mut screen = Screen::open(&document(PLAIN, 3, true, "", ""), true);
    let frames = screen.frames();
    let first = frames[0];
    assert_eq!(first.x + first.width, 295.);
    assert_eq!(frames[1].x + frames[1].width, first.x - 5.);
    screen.click([first.x + 14.5, first.y + first.height / 2.]);
    assert_eq!(screen.log(), "remove 1;");
    let point = screen.frames()[0];
    screen.click([point.x + point.width - 4., first.y + first.height / 2.]);
    assert_eq!(screen.selected(), ["P2"]);
    screen.press("left");
    assert_eq!(screen.selected(), ["P3"]);
    screen.press("right");
    screen.press("right");
    assert_eq!(screen.selected(), ["P2"]);
}

#[test]
fn a_pressed_token_leaves_another_field_focused_until_it_is_released() {
    let mut screen = Screen::open(&document(PLAIN, 3, true, "", r#"TextField("Other").id("other")"#), false);
    screen.focus("other");
    let clear = screen.clear(0);
    screen.click(clear);
    assert_eq!(screen.labels(), ["P2", "P3"]);
    assert_eq!(screen.focused(), ["Other"]);
    let body = screen.body(0);
    screen.click_released(body, [150., 150.]);
    assert_eq!(screen.focused(), ["Other"]);
    screen.click(body);
    assert_eq!(screen.selected(), ["P2"]);
    assert_eq!(screen.focused(), ["Find"]);
}

#[test]
fn arrows_keep_their_direction_through_a_right_to_left_field() {
    let mut screen = Screen::open(&document(PLAIN, 3, true, "ab", ""), true);
    screen.focus("t");
    screen.write("ab", 0);
    screen.press("left");
    assert!(screen.selected().is_empty());
    screen.press("backspace");
    screen.press("right");
    assert_eq!(screen.selected(), ["P2"]);
    screen.press("left");
    assert_eq!(screen.selected(), ["P3"]);
    screen.press("left");
    assert!(screen.selected().is_empty());
    let mut empty = Screen::open(&document(PLAIN, 3, true, "", ""), true);
    empty.focus("t");
    empty.press("right");
    empty.press("right");
    assert_eq!(empty.selected(), ["P2"]);
}

#[test]
fn an_added_token_scrolls_the_field_towards_its_end() {
    let mut screen = Screen::plain(40, false);
    assert_eq!(screen.frames()[14].y, 56.);
    screen.handler("add", 41);
    assert_eq!(screen.frames()[0], Frame::default());
    assert_eq!(screen.frames()[14].y, 4.);
    screen.focus("t");
    screen.wheel([100., 50.], 300., false);
    screen.handler("add", 42);
    let input = screen.input();
    assert_eq!(input.y + input.height, 104.);
}

#[test]
fn tokens_with_one_id_and_without_one_are_selected_one_by_one() {
    let source = r#"
        state log = ""
        state people = [["id": 1, "title": "Ann"], ["title": "Bo"]]
        state query = ""
        on rename(id) { people = [["id": 1, "title": "Eve"], ["title": "Bo"]] }
        TokenField("Find", text: $query, tokens: people).id("t").onRemove { log = log + "remove;" }
    "#;
    let mut screen = Screen::open(source, false);
    screen.focus("t");
    screen.press("left");
    assert_eq!(screen.selected(), ["Bo"]);
    screen.press("left");
    assert_eq!(screen.selected(), ["Ann"]);
    screen.press("right");
    screen.handler("rename", 0);
    assert_eq!(screen.selected(), ["Bo"]);
    screen.press("right");
    assert!(screen.selected().is_empty());
    assert_eq!(screen.log(), "");
}

#[test]
fn overflowing_fields_scroll_unless_busy() {
    for (modifier, scrolls) in [("", true), (".busy(true)", false)] {
        let field = format!("{PLAIN}{modifier}");
        let mut screen = Screen::open(&document(&field, 40, true, "", ""), false);
        let before = screen.frames();
        assert_eq!(before.last(), Some(&Frame::default()));
        screen.wheel([100., 50.], -30., false);
        if !scrolls {
            assert_eq!(screen.frames(), before);
            continue;
        }
        let index = screen.frames().iter().position(|&frame| frame != Frame::default()).unwrap();
        assert!(index > 0);
        let body = screen.body(index);
        screen.click(body);
        assert_eq!(screen.selected(), [format!("P{}", index + 1)]);
        for _ in index..39 {
            screen.press("right");
        }
        assert_eq!(screen.selected(), ["P40"]);
        let last = screen.frames()[39];
        assert_eq!(last.y + last.height, 104.);
    }
}

#[test]
fn an_overflowing_field_in_a_row_takes_the_wheel_of_the_row() {
    let source = format!(
        "state log = \"\"\nstate people = {}\nstate query = \"\"\nScrollView(axis: .horizontal) {{ {PLAIN}.frame(width: 300)\nTextField(\"Beside\").frame(width: 300) }}.id(\"row\")",
        people(40, false)
    );
    let mut screen = Screen::open(&source, false);
    let first = screen.frames()[0];
    let over = [first.x + first.width / 2., first.y + first.height / 2.];
    for _ in 0..5 {
        screen.wheel(over, -60., false);
    }
    let frames = screen.frames();
    let last = frames[39];
    assert_eq!(frames[0], Frame::default());
    assert_eq!((last.x - first.x, last.y - first.y), (156., 78.));
}

#[test]
fn the_bar_of_an_overflowing_field_can_be_dragged() {
    let mut screen = Screen::plain(40, false);
    screen.focus("t");
    let field = screen.named("t");
    let frame = screen.page.control_frame(field).unwrap();
    let x = frame.x + frame.width - 5.;
    screen.send(Touch::Hover { point: Point { x, y: 20. }, leave_local: None, content_changed: false });
    assert_eq!(screen.bars(), 1);
    screen.send(Touch::ClickPress { point: Point { x, y: 20. }, clicks: 1 });
    screen.send(Touch::MovePress { point: Point { x, y: 190. }, threshold: 3. });
    screen.send(Touch::Hover { point: Point { x, y: 190. }, leave_local: None, content_changed: false });
    assert_eq!(screen.offset("t"), 52.);
    screen.send(Touch::Release { point: Point { x, y: 190. }, window_local: None, cancelled: false });
    assert!(screen.page.snapshot().unwrap().layout.active_field(field).is_some());
    assert!(screen.selected().is_empty());
    assert_eq!(screen.log(), "");
}

#[test]
fn a_disabled_overflowing_field_has_no_bar() {
    let field = format!("{PLAIN}.disabled(true)");
    let mut screen = Screen::open(&document(&field, 40, false, "", ""), false);
    let at = screen.named("t");
    let layout = screen.page.snapshot().unwrap().layout;
    assert!(layout.layout.tree.content(layout.element(at as usize).unwrap()).height > 108.);
    screen.send(Touch::Hover { point: Point { x: 295., y: 50. }, leave_local: None, content_changed: false });
    assert_eq!(screen.bars(), 0);
}

#[test]
fn screen_readers_reach_tokens_before_the_text() {
    let mut screen = Screen::open(&document(PLAIN, 3, true, "abc", ""), false);
    assert_eq!(screen.labels(), ["P1", "P2", "P3"]);
    assert!(screen.row(Role::Tokens, "") < screen.row(Role::TextField, "Find"));
    screen.act(Role::Tokens, "", AccessAction::Token(1));
    assert_eq!(screen.selected(), ["P2"]);
    screen.press("backspace");
    screen.press("right");
    assert_eq!(screen.log(), "remove 2;");
    assert_eq!(screen.labels(), ["P1", "P3"]);
    screen.act(Role::Tokens, "", AccessAction::Token(1));
    assert_eq!(screen.selected(), ["P3"]);
}

#[test]
fn screen_readers_reveal_tokens_outside_the_visible_rows() {
    let mut screen = Screen::plain(40, true);
    assert_eq!(screen.frames()[39], Frame::default());
    screen.act(Role::Tokens, "", AccessAction::Token(39));
    let last = screen.frames()[39];
    assert_eq!(last.y + last.height, 104.);
}

#[test]
fn unusual_tokens_stay_within_the_field() {
    let field = r#"TokenField("Find", text: $query, tokens: ["One", ["name": "Two\nlines"], ["id": "x", "title": 5], 7]).frame(width: 20)"#;
    let mut screen = Screen::open(&document(field, 0, true, "", ""), false);
    assert_eq!(screen.labels(), ["One", "Two lines", "5", "7"]);
    let frames = screen.frames();
    assert!(frames.iter().all(|frame| frame.x + frame.width <= 20.), "{frames:?}");
    let (x, y) = top(frames[0]);
    screen.click([x + 1., y + frames[0].height / 2.]);
    screen.press("backspace");
    assert_eq!(screen.log(), "remove 0;");
}
