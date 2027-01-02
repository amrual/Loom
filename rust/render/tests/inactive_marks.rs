#![forbid(unsafe_code)]
use loom_compiler::{Options, libraries::Libraries};
use loom_runtime::{
    access::AccessHost,
    display::{Affine, Effect, Step},
    layout::{
        box_model::Size,
        engine::TextAnswer,
        page::{TextHost, TextItem},
    },
    model::{Frame, SlotId, Trust},
    page::{Page, Surface},
    session::{Event, Input},
};

struct Host;

impl AccessHost for Host {}

impl TextHost for Host {
    fn image(&mut self, _: &str) -> Size {
        Size::default()
    }

    fn text(&mut self, _: TextItem<'_>, _: f64) -> TextAnswer {
        TextAnswer { size: Size::default(), reusable: true }
    }
}

const START: f64 = 1.;
const DOT: &str = r##"Rect().fill("#ff0000").frame(width: 10, height: 10).keyframes(x: [0, 100], width: [10, 10], duration: 2, curve: "linear", repeat: true)"##;

fn compile(source: &str) -> Vec<u8> {
    let options = Options {
        trust: loom_compiler::Trust::App,
        prelude: None,
        libraries: &Libraries::standard(),
        resolver: None,
        source_id: None,
        lints: false,
        pixels: false,
    };
    loom_compiler::compile(source, &options).unwrap().document.encoded().unwrap()
}

fn lane(id: &str, mark: &str) -> String {
    format!("ZStack(alignment: .topLeading) {{ {mark} }}.frame(width: 120, height: 10, alignment: .topLeading).id(\"{id}\")")
}

fn column(views: &[String]) -> String {
    format!("VStack(alignment: .leading, spacing: 10) {{\n{}\n}}", views.join("\n"))
}

struct Window<'a> {
    page: Page<'a>,
    time: f64,
    inactive: bool,
    asked: Option<f64>,
}

impl<'a> Window<'a> {
    fn surface(time: f64, inactive: bool) -> Surface {
        Surface { viewport: Size { width: 200., height: 160. }, now: START + time, inactive, ..Surface::default() }
    }

    fn open(bytes: &'a [u8]) -> Self {
        let page = Page::open_bytes(bytes, Trust::App, &[], &[], Self::surface(0., false), &mut Host).unwrap();
        let mut window = Window { page, time: 0., inactive: false, asked: None };
        for _ in 0..3 {
            window.draw(0.);
        }
        window
    }

    fn send(&mut self, event: Event<'_>) {
        self.page.step(std::slice::from_ref(&event), &[], Self::surface(self.time, self.inactive), &mut Host).unwrap();
    }

    fn draw(&mut self, time: f64) {
        self.time = time;
        self.page.step(&[], &[], Self::surface(time, self.inactive), &mut Host).unwrap();
        let snapshot = self.page.snapshot().unwrap();
        self.asked = snapshot.display.drawing().and_then(|scene| {
            let elapsed = scene.frame_time().map_or(0., |at| (START + time - at).max(0.));
            scene.next_wake().map(|wake| (wake - elapsed).max(0.))
        });
    }

    fn run(&mut self, end: f64) -> i32 {
        let mut count = 0;
        while let Some(next) = self.asked.filter(|next| self.time + next < end + 0.001) {
            self.draw(self.time + next.max(0.001));
            count += 1;
        }
        count
    }

    fn reds(&self) -> Vec<[f64; 2]> {
        let snapshot = self.page.snapshot().unwrap();
        let scene = snapshot.display.drawing().unwrap();
        let mut turns = vec![(u32::MAX, Affine::moved(0., 0.))];
        let mut reds = Vec::new();
        for (at, command) in scene.commands.iter().enumerate() {
            while turns.last().unwrap().0 <= at as u32 {
                turns.pop();
            }
            let turn = turns.last().unwrap().1;
            let frame: Frame = match command.step {
                Step::Group { effect: Effect::Transform(own), end } => {
                    turns.push((end, own.then(turn)));
                    continue;
                }
                Step::Fill { shell, color } if color == [1., 0., 0., 1.] => shell.frame,
                _ => continue,
            };
            let frame = turn.bounds(frame);
            reds.push([frame.x, frame.y]);
        }
        reds.sort_by(|a, b| a[1].total_cmp(&b[1]));
        reds
    }
}

fn near(value: f64, expected: f64, what: &str) {
    assert!((value - expected).abs() <= 1., "{what}: {value} is not {expected}");
}

#[test]
fn a_mark_that_starts_meanwhile_waits_at_its_first_frame() {
    let source = |typing| format!("state typing = {typing}\n{}", column(&[lane("typing", &format!("if typing {{ {DOT} }}"))]));
    let shown = compile(&source(true));
    let left = Window::open(&shown).reds()[0][0];
    let bytes = compile(&source(false));
    let mut window = Window::open(&bytes);
    window.inactive = true;
    window.draw(0.5);
    window.send(Event::Set(SlotId(0), Input::Bool(true)));
    for time in [1., 1.4, 1.9] {
        window.draw(time);
        assert_eq!(window.asked, None, "{time}");
        near(window.reds()[0][0] - left, 0., "waiting");
    }
    window.inactive = false;
    window.draw(1.9);
    near(f64::from(window.run(2.3)), 24., "frames");
    near(window.reds()[0][0] - left, 20., "resumed");
}

#[test]
fn marks_in_rows_stand_and_go_on() {
    let source = format!(
        r##"
        ScrollView {{
            VStack(alignment: .leading, spacing: 10) {{
                for row in range(6) key row {{
                    HStack(spacing: 0) {{
                        if row % 2 == 0 {{ {} }}
                        Rect().fill("#0000ff").frame(width: 20, height: 10)
                    }}
                }}
            }}
        }}.fillWidth().fillHeight()
        "##,
        lane("row-\\(row)", DOT)
    );
    let bytes = compile(&source);
    let shown = |steps: &[(f64, bool)]| {
        let mut window = Window::open(&bytes);
        for &(time, inactive) in steps {
            window.inactive = inactive;
            window.draw(time);
        }
        let reds: Vec<_> = window.reds().iter().map(|red| red[0]).collect();
        (reds, window.asked)
    };
    let in_front = [(0.2, false), (0.4, false)];
    let behind = [in_front[0], in_front[1], (0.4, true), (0.9, true), (1.3, true)];
    let before = shown(&in_front).0;
    let (held, asked) = shown(&behind);
    assert_eq!(before.len(), 3);
    assert_eq!(held, before);
    assert_eq!(asked, None);
    let mut resumed = behind.to_vec();
    resumed.extend([(1.3, false), (1.7, false)]);
    let (later, asked) = shown(&resumed);
    assert_eq!(later.len(), 3);
    for (later, before) in later.iter().zip(&before) {
        near(later - before, 20., "resumed");
    }
    assert!(asked.is_some());
}

#[test]
fn a_move_ends_while_marks_stand() {
    let moving = r##"Rect().fill("#ff0000").frame(width: 10, height: 10).offset(x: moved ? 40 : 0)"##;
    let source = format!(
        "state moved = false\n{}",
        column(&[
            lane("mark", &format!("{moving}.animation(1).keyframes(opacity: [1, 0.6], duration: 2, curve: \"linear\", repeat: true)")),
            lane("card", &format!("{moving}.animation(0.4)")),
        ])
    );
    let bytes = compile(&source);
    let mut window = Window::open(&bytes);
    let left = window.reds()[0][0];
    window.draw(0.1);
    window.inactive = true;
    window.draw(0.1);
    window.time = 0.2;
    window.send(Event::Set(SlotId(0), Input::Bool(true)));
    window.draw(0.2);
    near(window.reds()[0][0] - left, 40., "mark");
    assert!(window.reds()[1][0] - left < 10., "{:?}", window.reds());
    assert!(window.asked.is_some());
    assert!(window.run(3.) < 40);
    assert_eq!(window.asked, None);
    near(window.reds()[1][0] - left, 40., "card");
}

#[test]
fn a_spinner_that_is_part_of_a_picture_asks_for_no_frames_while_it_stands() {
    let bytes = compile("Spinner().frame(width: 20, height: 20).blur(3)");
    let mut window = Window::open(&bytes);
    window.draw(0.025);
    let asked = window.asked.unwrap();
    assert!((asked - 0.015).abs() <= 0.0001, "{asked}");
    window.inactive = true;
    for time in [0.025, 0.5, 3.] {
        window.draw(time);
        assert_eq!(window.asked, None, "{time}");
    }
    window.inactive = false;
    window.draw(3.);
    let asked = window.asked.unwrap();
    assert!((asked - 0.015).abs() <= 0.0001, "{asked}");
}
