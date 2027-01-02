#![forbid(unsafe_code)]

use loom_compiler::{Options, libraries::Libraries};
use loom_runtime::access::AccessHost;
use loom_runtime::controls::Point;
use loom_runtime::controls::actions::Tap;
use loom_runtime::controls::batch::{Input as Held, TimedInput};
use loom_runtime::display::{Grid, HostWallpaper, Step as Drawn};
use loom_runtime::layout::box_model::Size;
use loom_runtime::layout::engine::TextAnswer;
use loom_runtime::layout::page::{TextHost, TextItem};
use loom_runtime::model::{SlotId, Trust};
use loom_runtime::page::{HostPlacement, LoopPause, Page, Scroll, Surface};
use loom_runtime::session::{Event, Input};

struct Words;

impl AccessHost for Words {}

impl TextHost for Words {
    fn text(&mut self, item: TextItem<'_>, limit: f64) -> TextAnswer {
        let width = item.text.chars().count() as f64 * 7.0;
        let size = if width > limit && limit > 0.0 {
            Size { width: limit, height: 16.0 * (width / limit).ceil() }
        } else {
            Size { width, height: 16.0 }
        };
        TextAnswer { size, reusable: true }
    }

    fn image(&mut self, _: &str) -> Size {
        Size::default()
    }
}

const THREAD: &str = r#"
state items = []
state open = false
if open {
    VStack(spacing: 0) {
        Text("Weekend plans").font(size: 16, weight: "semibold").padding(14).fillWidth().background(.background)
        ScrollView(anchor: .bottom) {
            List(spacing: 0) {
                for text, i in items key text {
                    HStack(spacing: 0) {
                        if i % 3 == 0 { Spacer() }
                        Text(text).font(size: 14).padding(h: 12, v: 8).frame(maxWidth: 420).background(.card).cornerRadius(18)
                        if i % 3 != 0 { Spacer() }
                    }.padding(h: 12, v: 4).fillWidth().transition("grow@0.9|shrink@0.9")
                }
            }
        }.grow().id("thread")
    }.fillWidth().fillHeight()
}
"#;

const THREAD_SIZE: Size = Size { width: 960.0, height: 1360.0 };
const CHAT_SIZE: Size = Size { width: 400.0, height: 400.0 };

#[derive(Clone, Copy)]
enum Step {
    Open,
    Wait,
    Rest,
    Scroll(f64),
    Replace,
}

struct Chat {
    page: Box<Page<'static>>,
    size: Size,
    later: bool,
    now: f64,
}

fn messages(prefix: &str) -> Vec<String> {
    (0..120)
        .map(|i| format!("{prefix}Message {i}{}", " and a few more words".repeat((i * 7 + 8) % 9)))
        .collect()
}

impl Chat {
    fn open(source: &str, size: Size, items: Vec<Input<'_>>, later: bool) -> Self {
        let options = Options {
            trust: loom_compiler::Trust::App,
            prelude: None,
            libraries: &Libraries::standard(),
            resolver: None,
            source_id: None,
            lints: false,
            pixels: false,
        };
        let bytes = loom_compiler::compile(source, &options).unwrap().document.encoded().unwrap();
        let page = Page::prepare_hosted(
            &bytes,
            Trust::App,
            &[(SlotId(0), Input::List(&items))],
            None,
            &[],
            Default::default(),
            Surface::default(),
            None,
            vec![],
            (HostWallpaper::Plain, 0),
            true,
            false,
            false,
            LoopPause::FollowWindow,
            &mut Words,
        )
        .unwrap();
        let mut chat = Self { page, size, later, now: 0.0 };
        chat.settle();
        chat
    }

    fn surface(&self) -> Surface {
        Surface {
            viewport: self.size,
            grid: Grid { factor: 1.0, backing: 1.0 },
            row_keep: Some(4.0),
            now: self.now,
            renders_frames: true,
            ..Surface::default()
        }
    }

    fn place(&mut self, mode: u8) {
        let options = HostPlacement {
            curve: None,
            heights: vec![],
            holds_hidden_pages: false,
            resize: false,
            reflow: false,
            margin: 250.0,
            least_pass_limit: 16_384,
            measures_per_view: 64,
            fractional: false,
        };
        let surface = self.surface();
        self.page
            .place_host_frames(&mut Words, surface, options, &[], Vec::new(), (self.later, mode, None))
            .unwrap();
    }

    fn step(&mut self, scrolls: &[Scroll]) {
        let surface = self.surface();
        self.page.step(&[], scrolls, surface, &mut Words).unwrap();
    }

    fn hear(&mut self, event: Held<'_>) {
        let (input, surface) = (TimedInput { time: self.now, event }, self.surface());
        self.page.step_inputs(&[], &[input], surface, &mut Words, |_, _, _| Tap::default()).unwrap();
    }

    fn send(&mut self, event: Event<'_>) {
        self.page.with_session(|session| session.step(&[event])).unwrap();
    }

    fn frame(&mut self, frame: usize) {
        self.now = frame as f64 / 60.0;
        self.settle();
    }

    fn settle(&mut self) {
        if !self.later {
            self.place(0);
        }
        self.step(&[]);
    }

    fn list(&self) -> u32 {
        let shown = self.page.snapshot().unwrap();
        shown.session.instances().iter().position(|item| item.kind == 12).unwrap() as u32
    }

    fn scroll(&mut self, distance: f64) {
        let instance = self.list();
        self.step(&[Scroll { instance, distance }]);
    }

    fn awaits(&self) -> bool {
        self.page.snapshot().unwrap().layout.awaits_rows()
    }

    fn play(later: bool, steps: &[Step]) -> Self {
        let items = messages("");
        let items = items.iter().map(|text| Input::Text(text)).collect();
        let mut chat = Self::open(THREAD, THREAD_SIZE, items, later);
        chat.frame(0);
        for (index, step) in steps.iter().enumerate() {
            match step {
                Step::Open => chat.send(Event::Set(SlotId(1), Input::Bool(true))),
                Step::Wait => {}
                Step::Rest => {
                    chat.page.set_keeps_hovered(true);
                    chat.page.set_looks_again(true);
                    chat.hear(Held::Hover { point: Point { x: 955.0, y: 700.0 }, leave_local: None, content_changed: false });
                }
                Step::Scroll(distance) => chat.scroll(*distance),
                Step::Replace => {
                    let texts = messages("Reply to ");
                    let items: Vec<_> = texts.iter().map(|text| Input::Text(text)).collect();
                    chat.send(Event::Set(SlotId(0), Input::List(&items)));
                }
            }
            chat.frame(index + 1);
        }
        chat
    }

    fn picture(&self) -> Vec<String> {
        let shown = self.page.snapshot().unwrap();
        let scene = shown.display.drawing().unwrap();
        let seen = |y: f64, height: f64| y + height > 0.0 && y < self.size.height;
        scene
            .commands
            .iter()
            .filter_map(|command| match command.step {
                Drawn::Fill { shell, .. } => seen(shell.frame.y, shell.frame.height).then(|| format!("{:?}", command.step)),
                Drawn::Group { effect, .. } => Some(format!("{effect:?}")),
                Drawn::Content(_) => None,
                step => Some(format!("{step:?}")),
            })
            .collect()
    }

    fn place_of_rows(&self) -> (f64, f64, Option<u32>) {
        let shown = self.page.snapshot().unwrap();
        let scroll = shown.layout.element(self.list() as usize).unwrap();
        let rows = shown.session.instances().iter().find_map(|item| shown.session.lazy_rows(item.identity));
        (
            shown.layout.layout.tree.offset(scroll).y,
            shown.layout.layout.tree.content(scroll).height,
            rows.map(|(count, _)| count),
        )
    }

    fn indicator(&self) -> f64 {
        let shown = self.page.snapshot().unwrap();
        let id = shown.session.instances()[self.list() as usize].identity;
        self.page.indicator_strength(id).unwrap()
    }
}

#[test]
fn a_chat_scrolled_while_it_opens_has_the_picture_of_one_opened_whole() {
    use Step::{Open, Scroll, Wait};
    let up = Scroll(-160.0);
    let films: &[(&str, &[Step])] = &[
        ("open", &[Open]),
        ("open, scroll", &[Open, up]),
        ("open, wait, scroll", &[Open, Wait, up]),
        ("open, scroll x 3", &[Open, up, up, up]),
    ];
    assert!(Chat::play(true, &[Open]).awaits());
    for (name, steps) in films {
        let (now, later) = (Chat::play(false, steps), Chat::play(true, steps));
        assert!(!now.picture().is_empty(), "{name}");
        assert_eq!(later.picture(), now.picture(), "{name}");
        if steps.len() > 1 {
            assert_eq!(later.place_of_rows(), now.place_of_rows(), "{name}");
        }
    }
    assert_ne!(Chat::play(true, &[Open]).picture(), Chat::play(true, &[Open, up]).picture());
}

#[test]
fn a_resting_pointer_sees_the_bar_without_finishing_an_opening() {
    use Step::{Open, Rest, Wait};
    let first = Chat::play(true, &[Rest, Open]);
    assert!(first.awaits());
    assert!(first.indicator() > 0.0);
    assert!(!Chat::play(true, &[Rest, Open, Wait]).awaits());
}

#[test]
fn the_scroll_bar_of_a_chat_opened_in_two_frames_stays_as_it_was() {
    use Step::{Open, Replace, Rest, Scroll, Wait};
    let (up, back) = (Scroll(-160.0), Scroll(400.0));
    let films: &[(&str, &[Step], bool)] = &[
        ("rest, open", &[Rest, Open], false),
        ("rest, open, wait", &[Rest, Open, Wait], true),
        ("scroll, back, replace", &[Open, Wait, up, back, Replace], true),
        ("scroll, back, replace, wait", &[Open, Wait, up, back, Replace, Wait], true),
        ("rest, open, wait, replace", &[Rest, Open, Wait, Wait, Replace], true),
    ];
    for (name, steps, shows) in films {
        let (now, later) = (Chat::play(false, steps), Chat::play(true, steps));
        assert_eq!(later.picture(), now.picture(), "{name}");
        assert_eq!(later.indicator(), now.indicator(), "{name}");
        if *shows {
            assert!(later.indicator() > 0.0, "{name}");
            assert_eq!(later.place_of_rows(), now.place_of_rows(), "{name}");
        } else {
            assert!(later.awaits(), "{name}");
        }
    }
    assert!(Chat::play(true, &[Open, Wait, Replace]).awaits());
}

fn rows(opening: &str, open: bool, row: &str, later: bool) -> Chat {
    let source = format!(
        r#"
import scroll
state items = []
state open = {open}
on show {{ {opening} }}
ZStack {{
    if open {{
        ScrollView(anchor: .bottom) {{ List(spacing: 0) {{ for i in items key i {{ {row}.id("m-\(i)") }} }} }}.fillWidth().fillHeight().id("thread").transition("slideRight").animation(.smooth)
    }}
}}.fillWidth().fillHeight()
"#
    );
    Chat::open(&source, CHAT_SIZE, (0..400).map(Input::Int).collect(), later)
}

#[test]
fn rows_of_a_chat_opened_in_two_frames_enter_as_those_built_at_once() {
    for (open, transition) in [(false, r#".transition("grow@0.9")"#), (true, r#".transition("grow@0.9")"#), (false, ""), (true, "")] {
        let row = format!("Rect().frame(height: 40).fillWidth(){transition}");
        let mut chats = [false, true].map(|later| rows("withAnimation(0.4) { open = true }", open, &row, later));
        for frame in 0..30 {
            for chat in &mut chats {
                if frame == 1 && !open {
                    chat.send(Event::Handler("show", &[]));
                }
                if frame >= if open { 1 } else { 2 } {
                    chat.scroll(-60.0);
                }
                chat.frame(frame);
            }
            assert_eq!(chats[1].picture(), chats[0].picture(), "{open} {transition} {frame}");
        }
        assert!(!chats[0].picture().is_empty(), "{open} {transition}");
    }
}

#[test]
fn a_redraw_leaves_the_rows_of_an_opening_and_a_finishing_placement_builds_them() {
    let mut chat = rows("", true, "Rect().frame(height: 30 + (i * 37) % 90).fillWidth()", true);
    assert!(chat.awaits());
    chat.page.pointer_route(Point { x: 200.0, y: 200.0 }, false).unwrap();
    chat.place(0);
    assert!(chat.awaits());
    chat.place(2);
    assert!(!chat.awaits());
}
