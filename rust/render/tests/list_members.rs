#![forbid(unsafe_code)]
use loom_compiler::{Options, libraries::Libraries};
use loom_runtime::{
    access::AccessHost,
    controls::{
        Point,
        actions::Tap,
        batch::{Input as Touch, TimedInput},
        wheel::Phase,
    },
    display::{Affine, Command, Effect, Grid, Op, Step},
    layout::{
        box_model::Size,
        engine::TextAnswer,
        page::{TextHost, TextItem},
    },
    model::{Frame, SlotId, Trust},
    page::{Page, Surface},
    session::{Event, Input, ListOp},
};
use std::collections::HashMap;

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

const PLAIN: &str = r##"
state rows = range(0, 40)
ScrollView { List(spacing: 0) { for row in rows key row {
    Rect().fill(row == 1 ? "#ff0000" : row == 30 ? "#00ff00" : "#0000ff").frame(width: 100, height: 20)
} } }.frame(height: 100).background("#ffffff")
"##;

const CLEAR: &str = r##"
state rows = range(0, 40)
ScrollView { List(spacing: 0) { for row in rows key row {
    ZStack { Rect().fill(row == 3 ? "#ff0000" : "#0000ff").frame(width: 40, height: 20) }.frame(width: 100, height: 20)
} } }.frame(height: 100).background("#ffffff")
"##;

const ACROSS: &str = r##"
state rows = range(0, 40)
ScrollView(.horizontal) { HList(spacing: 0) { for row in rows key row {
    ZStack { Rect().fill(row == 3 ? "#ff0000" : "#0000ff").frame(width: 20, height: 40) }.frame(width: 20, height: 100)
} } }.frame(width: 100, height: 100).background("#ffffff")
"##;

const WHITE: [u8; 3] = [255, 255, 255];
const RED: [u8; 3] = [255, 0, 0];
const BLUE: [u8; 3] = [0, 0, 255];
const GREEN: [u8; 3] = [0, 255, 0];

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

#[derive(Clone, Copy, Default)]
struct Look<'a> {
    animation: Option<f64>,
    fades: bool,
    backdrop: Option<&'a str>,
    rigid: bool,
}

struct View<'a> {
    page: Page<'a>,
    surface: Surface,
    leaving: HashMap<u64, Source>,
}

impl<'a> View<'a> {
    fn open(bytes: &'a [u8], look: Look<'_>) -> Self {
        let surface = Surface {
            viewport: Size { width: 100., height: 100. },
            now: 1.,
            row_keep: look.animation.map(|_| 100.),
            grid: Grid { backing: 1., factor: 1. },
            ..Default::default()
        };
        let mut page = Page::open_bytes(bytes, Trust::App, &[], &[], surface, &mut Host).unwrap();
        if let Some(duration) = look.animation {
            page.set_structural_animation(duration);
        }
        page.follow_row_moves(look.fades, look.backdrop);
        page.hold_row_content(look.rigid);
        let root = page.snapshot().unwrap().session.instances()[0].identity;
        page.watch_leaving_row(root);
        let mut view = View { page, surface, leaving: HashMap::new() };
        view.at(1.);
        view
    }

    fn send(&mut self, now: f64, event: Event<'_>) {
        self.surface.now = now;
        self.draw(std::slice::from_ref(&event));
    }

    fn draw(&mut self, events: &[Event<'_>]) {
        let mut before = self.sources();
        self.page.step(events, &[], self.surface, &mut Host).unwrap();
        let ids: Vec<_> = self.page.snapshot().unwrap().display.drawing().into_iter().flat_map(|scene| scene.exits.samples.iter().map(|sample| sample.id)).collect();
        for id in ids {
            if let Some(source) = before.remove(&id) {
                self.leaving.entry(id).or_insert(source);
            }
        }
    }

    fn move_rows(&mut self, now: f64, moves: &[(i64, i64)]) {
        let ops: Vec<_> = moves.iter().map(|&(key, to)| ListOp::Move { key: Input::Int(key), to, from: None }).collect();
        self.send(now, Event::ListOps { slot: SlotId(0), field: None, generation: None, ops: &ops });
    }

    fn scroll(&mut self, by: f64) {
        let event = Touch::Wheel {
            point: Point { x: 50., y: 50. },
            dx: 0.,
            dy: -by,
            phase: Phase::None,
            momentum: Phase::None,
            precise: true,
            modifiers: 0,
            inverted: false,
        };
        let input = TimedInput { time: self.surface.now, event };
        self.page.step_inputs(&[], &[input], self.surface, &mut Host, |_, _, _| Tap::default()).unwrap();
    }

    fn offset(&self) -> f64 {
        let snapshot = self.page.snapshot().unwrap();
        let root = snapshot.layout.root();
        snapshot.layout.layout.tree.offset(root).y
    }

    fn at(&mut self, now: f64) -> Picture {
        self.surface.now = now;
        self.draw(&[]);
        let snapshot = self.page.snapshot().unwrap();
        let scene = snapshot.display.drawing().unwrap();
        let ghosts = scene.exits.samples.iter().map(|sample| {
            let (commands, entered) = &self.leaving[&sample.id];
            let (pose, by) = sample.since(*entered);
            (sample.before.unwrap_or(usize::MAX), commands.clone(), by, pose.opacity)
        });
        Picture { commands: scene.commands.clone(), ghosts: ghosts.collect() }
    }

    fn sources(&self) -> HashMap<u64, Source> {
        let snapshot = self.page.snapshot().unwrap();
        let sources = snapshot.display.drawing().into_iter().flat_map(|scene| scene.exits.sources.iter().map(move |source| (scene, source)));
        let kept = sources.map(|(scene, source)| {
            let mut commands = scene.commands[source.start..source.end].to_vec();
            for command in &mut commands {
                if let Step::Group { end, .. } = &mut command.step {
                    *end -= source.start as u32;
                }
            }
            (source.id, (commands, source.entered))
        });
        kept.collect()
    }
}

type Source = (Vec<Command>, Option<loom_motion::element_transition::Pose>);

struct Picture {
    commands: Vec<Command>,
    ghosts: Vec<(usize, Vec<Command>, Affine, f64)>,
}

fn over([r, g, b, a]: [f64; 4], under: [f64; 4]) -> [f64; 4] {
    [r + under[0] * (1. - a), g + under[1] * (1. - a), b + under[2] * (1. - a), a + under[3] * (1. - a)]
}

fn back(by: Affine, [x, y]: [f64; 2]) -> [f64; 2] {
    let start = by.bounds(Frame::default());
    [(x - start.x) / by.a, (y - start.y) / by.d]
}

fn covers(f: Frame, [x, y]: [f64; 2]) -> bool {
    x > f.x && x < f.x + f.width && y > f.y && y < f.y + f.height
}

type Ghost = (usize, Vec<Command>, Affine, f64);

fn paint(commands: &[Command], ghosts: &[Ghost], range: std::ops::Range<usize>, at: [f64; 2], mut under: [f64; 4]) -> [f64; 4] {
    let mut next = range.start;
    while next < range.end {
        let here = next;
        for (before, own, by, opacity) in ghosts {
            if *before == here {
                let color = paint(own, &[], 0..own.len(), back(*by, at), [0.; 4]);
                under = over(color.map(|v| v * opacity), under);
            }
        }
        next += 1;
        let mut fill = |frame, [r, g, b, a]: [f64; 4]| {
            if covers(frame, at) {
                under = over([r * a, g * a, b * a, a], under);
            }
        };
        match commands[here].step {
            Step::Fill { shell, color } => fill(shell.frame, color),
            Step::Content(Op::Fill { frame, color, .. }) => fill(frame, color),
            Step::Group { effect, end } => {
                next = end as usize;
                let inside = here + 1..next;
                under = match effect {
                    Effect::Transform(by) => paint(commands, ghosts, inside, back(by, at), under),
                    Effect::Opacity(by) => over(paint(commands, ghosts, inside, at, [0.; 4]).map(|v| v * by), under),
                    Effect::Clip(shell) if !covers(shell.frame, at) => under,
                    _ => paint(commands, ghosts, inside, at, under),
                };
            }
            _ => {}
        }
    }
    under
}

impl Picture {
    fn color(&self, x: usize, y: usize) -> [u8; 3] {
        let at = [x as f64 + 0.5, y as f64 + 0.5];
        let color = paint(&self.commands, &self.ghosts, 0..self.commands.len(), at, [0.; 4]);
        [0, 1, 2].map(|channel| (color[channel] * 255.).round() as u8)
    }
}

#[test]
fn a_row_that_crosses_the_edge_of_the_screen_fades_in_its_place() {
    let leaving = (1, 30, 30, RED, 22, 0, 1, 100..=230, 255, BLUE);
    let coming = (30, 1, 10, BLUE, 24, 1, 0, 30..=180, 0, GREEN);
    let bytes = compile(PLAIN);
    for (row, fades) in [(leaving.clone(), true), (leaving, false), (coming.clone(), true), (coming, false)] {
        let (key, index, start_y, start, y, steady, fading, range, still, end) = row;
        let shown = |times: &[f64], x: usize, y: usize| {
            let mut view = View::open(&bytes, Look { animation: Some(1.), fades, ..Default::default() });
            view.move_rows(10., &[(key, index)]);
            times.iter().map(|&now| view.at(now)).last().unwrap().color(x, y)
        };
        assert_eq!(shown(&[10.], 50, start_y), start, "{key} {fades}");
        let middle = shown(&[10., 10.5], 50, y);
        assert_eq!(middle[steady], 255, "{key} {fades} {middle:?}");
        let expected = if fades { range } else { still..=still };
        assert!(expected.contains(&middle[fading]), "{key} {fades} {middle:?}");
        assert_eq!(shown(&[10., 11.5], 50, 30), end, "{key} {fades}");
    }
}

#[test]
fn a_row_that_fades_in_stands_on_its_backdrop() {
    let bytes = compile(&CLEAR.replace("row == 3 ?", "row == 1 ?"));
    let text = compile(r#"Rect().fill("text").frame(width: 100, height: 100)"#);
    let shown = |now, backdrop| {
        let mut view = View::open(&bytes, Look { animation: Some(1.), fades: true, backdrop, ..Default::default() });
        view.move_rows(10., &[(30, 1)]);
        view.at(10.);
        view.at(now).color(90, 30)
    };
    assert_eq!(shown(10.1, None), WHITE);
    let ink = View::open(&text, Look::default()).at(1.).color(50, 50);
    assert_ne!(ink, WHITE);
    assert_eq!(shown(10.1, Some("text")), ink);
    assert_eq!(shown(11.5, Some("text")), WHITE);
}

#[test]
fn a_scrolled_list_keeps_its_place_when_its_rows_move_to_the_top() {
    let bytes = compile(
        r##"
        state rows = range(0, 60)
        ScrollView { List(spacing: 0) { for row in rows key row {
            Rect().fill(row % 3 == 0 ? "#ff0000" : row % 3 == 1 ? "#00ff00" : "#0000ff").frame(width: 100, height: 20)
        } } }.frame(height: 100).background("#ffffff")
        "##,
    );
    let cases: [(&[i64], f64, [i64; 5]); 3] = [
        (&[10], 205., [9, 11, 12, 13, 14]),
        (&[40], 225., [10, 11, 12, 13, 14]),
        (&[10, 12], 225., [9, 11, 13, 14, 15]),
    ];
    let colors = |ids: [i64; 5]| ids.map(|id| [0, 1, 2].map(|channel| if channel == id % 3 { 255 } else { 0 }));
    for (moved, offset, ids) in cases {
        let mut view = View::open(&bytes, Look::default());
        let shown = |picture: Picture| [5, 25, 45, 65, 85].map(|y| picture.color(50, y));
        view.scroll(205.);
        assert_eq!(view.offset(), 205.);
        assert_eq!(shown(view.at(2.)), colors([10, 11, 12, 13, 14]));
        view.move_rows(2., &moved.iter().map(|&key| (key, 0)).collect::<Vec<_>>());
        assert_eq!(view.offset(), offset, "{moved:?}");
        assert_eq!(shown(view.at(3.)), colors(ids), "{moved:?}");
    }
}

#[test]
fn a_scrolled_grid_keeps_its_place_when_its_first_visible_cells_leave() {
    const PAINTS: [[u8; 3]; 5] = [[255, 0, 0], [0, 255, 0], [0, 0, 255], [255, 255, 0], [0, 255, 255]];
    let cases: [(&str, usize, f64, &[i64], std::ops::Range<usize>); 3] = [
        ("the first visible cell leaves", 0, 65., &[9], 10..25),
        ("the first two leave", 0, 65., &[9, 10], 11..26),
        ("the first cell leaves below the header", 40, 25., &[0], 1..13),
    ];
    for (name, header, offset, cells, ids) in cases {
        let bytes = compile(&format!(
            r##"
            state cells = range(0, 60)
            state paints = ["#ff0000", "#00ff00", "#0000ff", "#ffff00", "#00ffff"]
            ScrollView {{ VStack(spacing: 0, alignment: .leading) {{
                Rect().fill("#ffffff").frame(width: 100, height: {header})
                LazyGrid(columns: 3, spacing: 0, rowSpacing: 0) {{ for cell in cells key cell {{
                    Rect().fill(paints[cell % 5]).frame(width: 33, height: 20)
                }} }}.frame(width: 100)
            }} }}.frame(height: 100).background("#ffffff")
            "##
        ));
        let mut view = View::open(&bytes, Look::default());
        view.scroll(offset);
        assert_eq!(view.offset(), offset, "{name}");
        view.at(2.);
        let rest: Vec<_> = (0..60).filter(|id| !cells.contains(id)).map(Input::Int).collect();
        view.send(2., Event::Set(SlotId(0), Input::List(&rest)));
        let drawn = view.at(3.);
        let top = if header > 0 { 25 } else { 5 };
        assert_eq!(view.offset(), offset, "{name}");
        for (index, id) in ids.enumerate() {
            assert_eq!(drawn.color(16 + index % 3 * 33, top + index / 3 * 20), PAINTS[id % 5], "{name}, cell {id}");
        }
    }
}

#[test]
fn a_moving_row_with_a_backdrop_is_drawn_above_the_others_on_it() {
    let clear = compile(CLEAR);
    let across = compile(ACROSS);
    for (bytes, is_across) in [(&clear, false), (&across, true)] {
        for backdrop in [Some("accent"), Some("nothingOfThisName"), None] {
            let shown = |now, side, along| {
                let mut view = View::open(bytes, Look { animation: Some(1.), backdrop, ..Default::default() });
                view.move_rows(10., &[(3, 1)]);
                view.at(10.);
                let picture = view.at(now);
                if is_across { picture.color(along, side) } else { picture.color(side, along) }
            };
            let lifted = backdrop == Some("accent");
            let name = format!("{backdrop:?} {is_across}");
            assert_eq!(shown(10.5, 50, 40), if lifted { RED } else { BLUE }, "{name}");
            assert_eq!(shown(10.5, 90, 40) == WHITE, !lifted, "{name}");
            assert_eq!(shown(11.5, 90, 30), WHITE, "{name}");
            assert_eq!(shown(11.5, 50, 30), RED, "{name}");
        }
    }
}

#[test]
fn content_of_a_rigid_row_stays_with_its_row() {
    let bytes = compile(
        r##"
        state tall = false
        ScrollView { List(spacing: 0) { for row in range(0, 10) key row {
            HStack(spacing: 0) { Rect().fill("#000000").frame(width: 10, height: 10) }.frame(width: 100, height: row == 0 && tall ? 60 : 20)
        } } }.frame(height: 100).background("#ffffff")
        "##,
    );
    for rigid in [true, false] {
        let mut view = View::open(&bytes, Look { animation: Some(1.), rigid, ..Default::default() });
        view.send(10., Event::Set(SlotId(0), Input::Bool(true)));
        let start = view.at(10.);
        let first = (0..100).find(|&y| (0..100).any(|x| start.color(x, y) == [0, 0, 0]));
        assert_eq!(first, Some(if rigid { 25 } else { 5 }), "{rigid}");
    }
}
