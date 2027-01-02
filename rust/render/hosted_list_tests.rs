use super::*;

const LIST: [f64; 2] = [300., 400.];
const STACKS: [&str; 2] = ["LazyVStack(spacing: 3)", "VStack(spacing: 3)"];

#[derive(Clone, Copy, Default)]
pub(super) struct Rolling {
    held: Option<[f64; 2]>,
    rolled: bool,
    turns: bool,
    glides: bool,
    rolls: bool,
    pointer: Option<[f64; 2]>,
}

#[derive(Clone, Copy)]
pub(super) enum Act {
    Rest,
    Wheel { at: [f64; 2], by: [f64; 2], precise: bool },
    Lift,
    Glide(f64),
    Press(f64),
    Release(f64),
    Over([f64; 2]),
    PressAt([f64; 2]),
    ReleaseAt([f64; 2]),
    Key(&'static str, bool),
    Bar(i64, f64, bool),
    Click(f64, f64),
    Tab { back: bool },
    Type(&'static str),
    Call(&'static str),
    Do(fn(&mut Page)),
}

use Act::*;

const fn wheel(dy: f64) -> Act {
    turn(dy, 260.)
}

const fn notch(dy: f64) -> Act {
    Wheel { at: [150., 260.], by: [0., dy], precise: false }
}

const fn turn(dy: f64, y: f64) -> Act {
    Wheel { at: [150., y], by: [0., dy], precise: true }
}

const fn aside(dx: f64, y: f64) -> Act {
    Wheel { at: [150., y], by: [dx, 0.], precise: true }
}

const fn tap(y: f64) -> [Act; 2] {
    [Press(y), Release(y)]
}

fn key(name: &'static str) -> Act {
    Key(name, false)
}

fn joined(parts: &[&[Act]]) -> Vec<Act> {
    parts.concat()
}

const fn rests<const N: usize>() -> [Act; N] {
    [Rest; N]
}

fn host() -> [Vec<u8>; 4] {
    [num(0.), num(0.), int(0), flag(true)]
}

impl Page {
    fn turn(&mut self, at: [f64; 2], events: &[Vec<u8>]) -> (bool, bool) {
        let place = list(&[num(at[0]), num(at[1]), int(0)]);
        let packet = [b"LPI1".to_vec(), list(&[self.surface(), list(&[]), place, list(events)])].concat();
        let reply = read(loom_bridge::loom_page_input(self.id, packet.as_ptr(), packet.len()));
        let mut answer = Reader(&reply[4..]);
        let consumed = answer.byte() != 0;
        let looks = answer.count();
        answer.take(5 * looks);
        (consumed, !answer.0.is_empty())
    }

    fn scrolled(&mut self, at: [f64; 2], by: [f64; 2], precise: bool, phase: i64, momentum: i64) -> bool {
        let line = if precise { 1. } else { 40. };
        let event = [
            int(3), num(at[0]), num(at[1]), num(by[0] / line), num(by[1] / line), int(phase), int(momentum), flag(precise), int(0), flag(true),
        ];
        let settings = [list(&[int(9), flag(self.wheel.rolls), flag(false)]), list(&[int(24), flag(false)]), list(&[int(23), flag(true)])];
        let (consumed, moved) = self.turn(at, &[&settings[..], &[list(&event)]].concat());
        let begins = phase == 0 && momentum == 0;
        self.wheel = Rolling { held: (begins && precise).then_some(at), rolled: !precise, turns: true, ..self.wheel };
        self.wheel.glides |= begins;
        if moved || begins {
            self.wheel.pointer = Some(at);
            self.follow_pointer();
        }
        consumed
    }

    pub(super) fn follow_pointer(&mut self) {
        let Some([x, y]) = self.wheel.pointer else { return };
        if self.observe(&[text("pointer"), num(x), num(y), flag(false)])[0] & 1 != 0 {
            self.point([x, y], &[int(2), num(x), num(y), vec![0], flag(true)]);
        }
    }

    pub(super) fn settle_wheel(&mut self) {
        if self.wheel.turns {
            self.wheel.turns = self.turn([0.; 2], &[list(&[int(23), flag(true)]), list(&[int(24), flag(false)]), list(&[int(10)])]).0;
            self.wheel.rolled &= self.wheel.turns;
        }
    }

    fn roll(&mut self) {
        if self.wheel.turns && self.wheel.rolled {
            self.wheel.turns = self.turn([0.; 2], &[list(&[int(10)])]).0;
            self.wheel.rolled = self.wheel.turns;
        }
    }

    fn press(&mut self, at: [f64; 2]) {
        self.wheel.glides = false;
        self.wheel.pointer = Some(at);
        self.down(at);
        self.input(&host(), &[list(&[int(16), vec![0], num(at[0]), num(at[1]), int(1), flag(false)])]);
    }

    fn editor(&mut self) -> Option<Vec<u8>> {
        let field = self.observe(&[text("editing")]);
        let mut field = Reader(&field);
        if field.0.is_empty() {
            return None;
        }
        let lease = field.whole();
        field.count();
        Some(list(&[int(self.id as i64), int(field.whole()), int(lease)]))
    }

    fn key(&mut self, name: &str, repeats: bool) {
        match self.editor() {
            Some(editor) => {
                let letter = if name.len() == 1 { text(name) } else { vec![0] };
                self.input(&[&host()[..], &[editor]].concat(), &[list(&[int(11), text(name), letter, int(0)])]);
            }
            None => self.input(&host(), &[list(&[int(4), text(name), flag(repeats)])]),
        }
    }

    pub(super) fn act(&mut self, act: Act) {
        match act {
            Rest => (),
            Wheel { at, by, precise } => {
                self.wheel.glides = false;
                self.scrolled(at, by, precise, 0, 0);
            }
            Lift => {
                if let Some(at) = self.wheel.held.take() {
                    self.scrolled(at, [0.; 2], true, 8, 0);
                    self.wheel.glides = true;
                }
            }
            Glide(dy) => {
                self.wheel.glides = self.wheel.glides && self.scrolled([150., 260.], [0., dy], true, 0, 4);
            }
            Press(y) => self.press([150., y]),
            Over(at) => {
                self.wheel.pointer = Some(at);
                self.hover(at);
            }
            PressAt(at) => self.press(at),
            ReleaseAt(at) => self.up(at),
            Click(x, y) => {
                self.press([x, y]);
                self.up([x, y]);
            }
            Tab { back } => {
                self.input(&host(), &[list(&[int(5), flag(!back)]), list(&[int(19)])]);
                self.input(&host(), &[list(&[int(15)])]);
            }
            Type(letters) => {
                if let Some(editor) = self.editor() {
                    self.input(&[&host()[..], &[editor]].concat(), &[list(&[int(12), text(letters)])]);
                }
            }
            Call(name) => self.send(&[int(1), text(name), list(&[])]),
            Release(y) => self.up([150., y]),
            Key(name, repeats) => self.key(name, repeats),
            Bar(code, y, whole) => {
                let more = match code {
                    0 if whole => vec![int(1), flag(true)],
                    0 => vec![int(1)],
                    1 => vec![vec![0], flag(false), int(1)],
                    _ => vec![num(3.)],
                };
                let held = if whole { 4 | 1 << 19 } else { 0 };
                self.input(&[num(296.), num(y), int(held), flag(true)], &[list(&[vec![int(code), num(296.), num(y)], more].concat())]);
            }
            Do(act) => act(self),
        }
    }

    fn shift_list(&mut self, by: f64) {
        let (at, from) = self.motion().unwrap();
        self.request(&[text("render"), self.surface(), list(&[list(&[int(at), num(by), num(from)])])]);
    }

    fn motion(&self) -> Option<(i64, f64)> {
        let motion = read(loom_bridge::loom_page_motion(self.id));
        let mut motion = Reader(&motion);
        motion.take(17);
        if motion.0.is_empty() {
            return None;
        }
        let at = motion.count() as i64;
        motion.take(20);
        Some((at, motion.number()))
    }

    fn offset(&self) -> f64 {
        self.motion().map_or(-1., |motion| motion.1)
    }
}

pub(super) struct Known {
    pub(super) picture: Vec<u8>,
    pub(super) events: Vec<String>,
    offsets: Vec<f64>,
    values: Vec<Vec<u8>>,
}

pub(super) fn known(name: &str) -> Vec<Known> {
    const FRAMES: &[u8] = include_bytes!("../../Devkit/desktop/Tests/LoomDesktopTests/CheckScreens/RustHostedPage.json.zst");
    static CASES: std::sync::LazyLock<Vec<u8>> =
        std::sync::LazyLock::new(|| loom_wire_bytes::decode_zstandard(FRAMES, 32_972_922).unwrap());
    let cases = std::str::from_utf8(&CASES).unwrap();
    let name = if name.contains('.') { name } else { &format!("RustHostedPageTests.{name}") };
    let (_, case) = cases.split_once(&format!("\"{name}\":")).unwrap();
    let case = &case[..case.find("}]").unwrap() + 2];
    let Some(Value::List(frames)) = json::read(case.as_bytes(), usize::MAX, 9, true) else { panic!("{name}") };
    let bytes = |value: &Value| match value {
        Value::String(text) => loom_wire_bytes::decode_base64(text.as_bytes()).unwrap(),
        Value::Null => vec![],
        value => panic!("{value:?}"),
    };
    let items = |value: Option<&Value>| match value {
        Some(Value::List(items)) => items.to_vec(),
        None => vec![],
        value => panic!("{value:?}"),
    };
    let frame = |frame: &Value| {
        let Value::Record(frame) = frame else { panic!("{frame:?}") };
        let offset = |value: &Value| match value {
            Value::Int(n) => *n as f64,
            Value::Double(n) => *n,
            value => panic!("{value:?}"),
        };
        Known {
            picture: bytes(frame.get("picture").unwrap()),
            events: items(frame.get("events")).iter().map(|event| event.as_str().unwrap().to_string()).collect(),
            offsets: items(frame.get("offsets")).iter().map(offset).collect(),
            values: items(frame.get("values")).iter().map(bytes).collect(),
        }
    };
    frames.iter().map(frame).collect()
}

struct Run<'a> {
    source: &'a str,
    names: &'a [&'a str],
    state: Vec<(&'static str, Vec<u8>)>,
    size: [f64; 2],
    flags: i64,
    rolls: bool,
}

impl Run<'_> {
    fn play(&self, acts: &[Act]) -> Known {
        let mut page = Page::start(self.source, self.size, &self.state);
        (page.flags, page.next) = (self.flags, 0.);
        page.wheel.rolls = self.rolls;
        let offsets = std::rc::Rc::new(RefCell::new(Vec::new()));
        let steps = acts.iter().enumerate().map(|(at, &act)| {
            let (offsets, rolls) = (offsets.clone(), self.rolls);
            Box::new(move |page: &mut Page| {
                offsets.borrow_mut().push(page.offset());
                page.next = (at + 1) as f64 / 60.;
                page.now = page.next;
                page.act(act);
                if rolls {
                    page.roll();
                }
            }) as Step
        });
        let (page, _, picture) = film(page, steps.collect());
        let values = self.names.iter().map(|name| page.value(name)).collect();
        Known { picture, events: vec![], offsets: offsets.take(), values }
    }

    fn compare(&self, known: &mut impl Iterator<Item = Known>, acts: &[Act], pictures: &[usize], keeps: Keeps, message: &str) {
        for steps in pictures.iter().copied().filter(|&steps| steps <= acts.len()).chain([acts.len()]) {
            let (shown, known) = (self.play(&acts[..steps]), known.next().unwrap());
            assert_eq!(shown.values, known.values, "{message} {steps}");
            let places = if keeps == Keeps::AllButBar && message.starts_with("Lazy") { 0 } else { steps };
            assert!(known.offsets.is_empty() || known.offsets.len() == steps);
            for (step, (a, b)) in shown.offsets.iter().zip(&known.offsets).enumerate().take(places) {
                assert!((a - b).abs() <= 0.01, "{message} {steps} step {step}: {a} is not {b}");
            }
            if cfg!(target_os = "linux") {
                let [shown, known] = [shown.picture, known.picture].map(|picture| pixels(&picture));
                let is_same = |width| shown.enumerate_pixels().zip(known.pixels()).all(|((x, _, a), b)| x >= width || a == b);
                assert!(is_same(300) || keeps == Keeps::AllButBar && is_same(290), "picture of {message} {steps}");
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Keeps {
    All,
    AllButBar,
}

#[derive(Clone, Copy)]
struct Rows<'a> {
    width: &'a str,
    height: &'a str,
    look: &'a str,
    special: &'a str,
    foot: &'a str,
    alone: bool,
    rolls: bool,
    keeps: Keeps,
}

impl Default for Rows<'_> {
    fn default() -> Self {
        Self { width: "280", height: "24 + (i % 5) * 7", look: "", special: "", foot: "", alone: false, rolls: false, keeps: Keeps::All }
    }
}

impl Rows<'_> {
    fn source(&self, stack: &str) -> String {
        let Self { width, height, look, special, foot, alone, .. } = self;
        let row = format!(
            r##"Text("Row \(i) \(last == i ? "on" : "")").padding(6).frame(width: {width}, height: {height}).background(last == i ? "#ff8800" : "#dde4ff").onTap {{ last = i; log = log + "\(i)," }}{look}"##
        );
        let head = if *alone { "" } else { r#"VStack(spacing: 0) { Text("Last \(log)").frame(width: 300, height: 40)"# };
        let tail = if *alone { "" } else { "}" };
        let anchor = if foot.is_empty() { "" } else { "(anchor: .bottom)" };
        let end = if special.is_empty() { "" } else { " }" };
        let tall = if !foot.is_empty() { "" } else if *alone { ", height: 400" } else { ", height: 360" };
        format!(
            r#"
            import scroll
            state rows = []
            state last = -1
            state draft = "a"
            state log = ""
            state box = null
            state wide = false
            on timed() {{ withAnimation(0.3) {{ wide = !wide }} }}
            {head}
                ScrollView{anchor} {{ {stack} {{ for i in rows key i {{ {special}{row}{end} }} }} }}.frame(width: 300{tall})
                {foot}
            {tail}
            "#
        )
    }

    fn compare(&self, known: &mut impl Iterator<Item = Known>, acts: &[Act], stacks: &[&str], pictures: &[usize]) {
        for stack in stacks {
            let source = self.source(stack);
            let run = Run { source: &source, names: &["log"], state: vec![("rows", numbers(100..300))], size: LIST, flags: SHARP, rolls: self.rolls };
            run.compare(known, acts, pictures, self.keeps, stack);
        }
    }
}

fn compare(name: &str, runs: &[(Rows, &[Act], &[&str], &[usize])]) {
    let _guard = exclusive();
    let mut known = known(name).into_iter();
    for (rows, acts, stacks, pictures) in runs {
        rows.compare(&mut known, acts, stacks, pictures);
    }
    assert!(known.next().is_none());
}

fn numbers(rows: std::ops::Range<i64>) -> Vec<u8> {
    list(&rows.map(int).collect::<Vec<_>>())
}

#[test]
fn a_press_on_a_page_that_is_only_a_list_keeps_its_place() {
    let acts = joined(&[&[wheel(-333.)], &tap(200.), &[Rest, wheel(-41.)], &tap(120.), &[Rest]]);
    compare("testAPressOnAPageThatIsOnlyAListKeepsItsPlaceInRustAsInSwift", &[(Rows { alone: true, ..Default::default() }, &acts, &STACKS, &[2, 3, 5, 6])]);
}

#[test]
fn presses_beside_and_on_the_knob_move_a_list_once() {
    const fn down(y: f64) -> Act {
        Bar(0, y, false)
    }
    const fn up(y: f64) -> Act {
        Bar(1, y, false)
    }
    const fn drag(y: f64) -> Act {
        Bar(6, y, false)
    }
    let acts = [
        Rest, down(390.), up(390.), Rest, down(390.), drag(380.), Rest, up(380.), Bar(0, 200., true), drag(260.), Rest, up(260.), down(60.), up(60.), Rest, down(230.),
        drag(120.), up(120.), wheel(-40.), down(390.), up(390.), Rest,
    ];
    let lazy = [Rest, down(390.), up(390.), Rest, down(390.), up(390.), Rest, down(45.), up(45.), Rest];
    compare("testPressesBesideAndOnTheKnobMoveAListOnceInRustAsInSwift", &[
        (Rows::default(), &acts, &STACKS[1..], &[2, 5, 7, 9, 11, 14, 17, 20]),
        (Rows { keeps: Keeps::AllButBar, ..Default::default() }, &lazy, &STACKS[..1], &[2, 5, 8]),
    ]);
}

#[test]
fn a_change_with_a_time_runs_while_a_list_scrolls_glides_or_is_pulled() {
    let end = joined(&[&rests::<24>(), &[wheel(-20.)], &tap(200.), &[Rest]]);
    let runs = [
        joined(&[&[wheel(-300.), Call("timed"), Rest, wheel(-40.), Rest, wheel(-30.)], &tap(200.), &end]),
        joined(&[&[wheel(-60.), wheel(-70.), Lift, Glide(-65.), Call("timed"), Glide(-50.), Glide(-40.), Glide(-30.), Glide(-20.)], &end]),
        joined(&[&[wheel(9.), wheel(20.), Call("timed"), wheel(5.), Rest, Lift], &end]),
        joined(&[&[wheel(9.), wheel(20.), Lift, Call("timed"), Rest, Call("timed")], &end]),
    ];
    let looks = [("wide ? 200 : 280", "24 + (i % 5) * 7"), ("280", "(wide ? 34 : 24) + (i % 5) * 7")];
    let runs = looks.iter().flat_map(|&(width, height)| {
        runs.iter().map(move |acts| (Rows { width, height, ..Default::default() }, &acts[..], &STACKS[..], &[3, 4, 5, 6, 7, 8, 9, 10, 11][..]))
    });
    compare("testAChangeWithATimeRunsWhileAListScrollsGlidesOrIsPulledInRustAsInSwift", &runs.collect::<Vec<_>>());
}

#[test]
fn a_press_on_a_strip_pulled_sideways_leaves_it_where_it_is() {
    let special = r##"
        if i == 104 {
            ScrollView(.horizontal, wheel: "horizontal") { HStack(spacing: 4) { for j in range(14) key j { Text("\(j)").frame(width: 60, height: 50).background(last == j ? "#ff8800" : "#cce8cc").onTap { last = j; log = log + "s\(j)," } } } }.frame(width: 280, height: 50)
        } else {
    "##;
    let runs = [(20., 30.), (-5000., -30.)].map(|(first, back)| {
        joined(&[&[aside(first, 230.), aside(back, 230.)], &tap(230.), &[aside(back / 3., 230.), Lift], &rests::<30>(), &tap(230.), &[Rest]])
    });
    let runs = runs.each_ref().map(|acts| (Rows { special, ..Default::default() }, &acts[..], &STACKS[..], &[2, 3, 4, 5, 6, 38][..]));
    compare("testAPressOnAStripPulledSidewaysLeavesItWhereItIs", &runs);
}

#[test]
fn a_list_goes_on_after_a_jump_to_a_row() {
    let special = r#"
        if i % 50 == 3 {
            Text("Jump").frame(width: 280, height: 30).id("row\(i)").onTap { scroll.to("row\((i + 50) % 200 + 100)", "top", i > 200) }
        } else {
    "#;
    let acts = joined(&[
        &[wheel(-30.)], &tap(125.), &[Rest, Rest, wheel(-5.)], &tap(50.), &[Rest, Rest], &rests::<160>(), &[wheel(-60.)], &tap(260.), &[Rest],
    ]);
    compare("testAJumpToARowIsDrawnBySwiftAndTheListGoesOnInRust", &[(Rows { special, ..Default::default() }, &acts, &STACKS[1..], &[2, 3, 4, 5, 6, 8, 12])]);
}

#[test]
fn a_press_while_a_list_is_pulled_leaves_it_where_it_is() {
    let top = joined(&[
        &[wheel(9.), wheel(20.)], &tap(200.), &[Lift, Rest], &tap(200.), &rests::<6>(), &[wheel(-300.)], &tap(200.), &[wheel(-20.), Rest],
    ]);
    let end = joined(&[
        &[wheel(-350.); 22], &[wheel(-137.), wheel(-20.)], &tap(200.), &[Lift, Rest], &tap(200.), &rests::<6>(), &[wheel(300.)], &tap(200.), &[wheel(20.), Rest],
    ]);
    compare("testAPressWhileAListIsPulledLeavesItWhereItIs", &[
        (Rows::default(), &top, &STACKS, &[4, 6, 8, 10, 16]),
        (Rows::default(), &end, &STACKS, &[25, 27, 29, 31, 37]),
    ]);
}

#[test]
fn a_press_right_after_the_host_moved_a_list_lights_the_row_under_it() {
    let moved = Do(|page| {
        page.shift_list(70.);
        page.act(Press(200.));
    });
    let acts = [wheel(-100.), Rest, moved, Rest, Rest, Release(200.), Rest, wheel(-20.), Rest];
    compare("testAPressRightAfterTheHostMovedAListLightsTheRowUnderItInRustAsInSwift", &[(Rows::default(), &acts, &STACKS, &[3, 4, 5])]);
}

#[test]
fn the_row_under_a_resting_pointer_lights_while_a_list_scrolls() {
    let over = Over([150., 260.]);
    let scrolls = joined(&[
        &[over, Rest, wheel(-120.), Rest, wheel(-47.), wheel(31.), Lift, Glide(-65.), Glide(-40.), Rest], &tap(260.), &[Rest],
    ]);
    let rolls = joined(&[&[over, Rest, notch(-240.)], &rests::<24>(), &[Rest]]);
    let looks = [r##".hoverColor("#00ff00")"##, r##".hoverColor("#00ff00").onHover { if hovering { log = log + "h\(i)," } }"##];
    let runs = looks.iter().flat_map(|look| {
        [
            (Rows { look, ..Default::default() }, &scrolls[..], &STACKS[..], &[3, 4, 5, 6, 7, 8, 9, 10, 11][..]),
            (Rows { look, rolls: true, keeps: Keeps::AllButBar, ..Default::default() }, &rolls, &STACKS[1..], &[4, 6, 9, 14, 20]),
        ]
    });
    compare("testTheRowUnderARestingPointerLightsWhileAListScrollsInRustAsInSwift", &runs.collect::<Vec<_>>());
}

#[test]
fn appearance_changes_beside_and_inside_resting_rows() {
    let [show, hide] = [Do(|page| page.set("wide", flag(true))), Do(|page| page.set("wide", flag(false)))];
    let special = r##"if wide { Text("Item").frame(height: 44).onAppear { log = log + "a\(i)," }.onDisappear { log = log + "d\(i)," } } else {"##;
    let foot = r##"if wide { Text("Footer").frame(height: 24).onAppear { log = log + "in," }.onDisappear { log = log + "out," } }"##;
    let rows = Rows { special, foot, height: "44", ..Default::default() };
    compare("testAppearanceChangesBesideAndInsideStationaryRows", &[(rows, &[Rest, Rest, show, Rest, hide, Rest], &["List(spacing: 0)"], &[2, 3, 4, 5])]);
}

#[test]
fn rows_inserted_above_keep_the_place_of_a_list() {
    let runs = [Do(|page| page.set("rows", numbers(99..300))), Do(|page| page.set("rows", numbers(80..300)))].map(|insert| {
        [
            joined(&[&[wheel(-900.), Rest, insert, Rest], &tap(200.), &[wheel(-40.)], &tap(260.), &[Rest]]),
            joined(&[&[wheel(-200.), wheel(200.), wheel(60.), insert, Rest, wheel(-90.)], &tap(200.), &[Rest]]),
            joined(&[&[wheel(-900.), Lift, Glide(-60.), insert, Glide(-50.), Glide(-40.)], &tap(200.), &[Rest]]),
        ]
    });
    let runs = runs.iter().flat_map(|[rest, back, glide]| {
        [(rest, [3, 4]), (back, [3, 4]), (glide, [4, 5])].map(|(acts, pictures)| (Rows::default(), &acts[..], &STACKS[..], pictures))
    });
    let runs = runs.collect::<Vec<_>>();
    let runs = runs.iter().map(|(rows, acts, stacks, pictures)| (*rows, *acts, *stacks, &pictures[..]));
    compare("testRowsInsertedAboveKeepThePlaceOfAListInRustAsInSwift", &runs.collect::<Vec<_>>());
}

#[test]
fn a_list_keeps_its_end_when_a_field_below_it_grows() {
    let foot = r##"
        for line in range(length(draft)) key line { Rect().fill("#cce8cc").frame(width: 300, height: 20) }
        TextField("Message", text: $draft).frame(width: 300, height: 36)
    "##;
    let send = Do(|page| page.set("rows", numbers(100..301)));
    let together = Do(|page| [Press(385.), Release(385.), Type("b")].into_iter().for_each(|act| page.act(act)));
    let field = tap(385.);
    let acts = joined(&[&field, &[Type("b"), Rest, Type("b"), Rest, send, Rest], &tap(200.), &field, &[Rest, together, Rest, Rest]]);
    compare("testAListKeepsItsEndWhenAFieldBelowItGrows", &[(Rows { foot, ..Default::default() }, &acts, &STACKS, &[])]);
}

fn compare_keys(name: &str, runs: &[(&str, &[Act], i64)]) {
    let _guard = exclusive();
    let mut known = known(name).into_iter();
    for &(source, acts, flags) in runs {
        let run = Run { source, names: &["log"], state: vec![], size: [400., 240.], flags: SHARP | flags, rolls: false };
        run.compare(&mut known, acts, &(1..acts.len()).collect::<Vec<_>>(), Keeps::All, "keys");
    }
    assert!(known.next().is_none());
}

const TAB: Act = Tab { back: false };
const BACK: Act = Tab { back: true };

#[test]
fn the_ring_of_the_keyboard_focus_is_drawn() {
    let page = r##"
        state log = ""
        state on = false
        state level = 0.4
        state shows = true
        state off = false
        on hide() { shows = !shows }
        on lock() { off = !off }
        VStack(spacing: 8) {
            HStack(spacing: 8) {
                Text("Round").padding(8).background("#ffcc88").cornerRadius(12).onTap { log = log + "r" }
                if shows { Text("Leaves").padding(8).background("#88ccff").onTap { log = log + "l"; shows = false } }
                Text("Locks").padding(8).background("#ccff88").disabled(off).onTap { log = log + "k" }
            }
            Toggle(on).onTap { on = !on; log = log + "t" }
            Slider(value: $level).frame(width: 200, height: 20)
            Text(log).frame(width: 300, height: 20)
        }
    "##;
    let acts = [
        Rest, TAB, Rest, key("space"), TAB, Rest, key("enter"), Rest, BACK, TAB, key("space"), Rest, TAB, key("right"), key("right"), Rest, BACK, BACK, Call("lock"), Rest,
        TAB, BACK, BACK, Call("hide"), TAB, Rest, Call("hide"), Rest, TAB, key("escape"), Rest, TAB, Click(200., 230.), Rest, TAB, Rest,
    ];
    compare_keys("testTheRingOfTheKeyboardFocusIsDrawnByRustAsInSwift", &[(page, &acts, 0), (page, &acts, RIGHT_TO_LEFT)]);
}

#[test]
fn the_focus_moves_a_list_that_the_wheel_moved() {
    const fn turned(dy: f64) -> Act {
        Wheel { at: [200., 150.], by: [0., dy], precise: true }
    }
    let pages = ["LazyVStack(spacing: 6)", "VStack(spacing: 6)"].map(|stack| {
        let page = format!(
            r##"
            state log = ""
            state rows = range(40)
            on more() {{ rows = [100, 101, 102] + rows }}
            VStack(spacing: 0) {{
                Text(log).frame(width: 300, height: 30)
                ScrollView {{ {stack} {{ for i in rows key i {{ Text("Row \(i)").frame(width: 280, height: 24 + (i % 5) * 7).background("#dde4ff").onTap {{ log = log + "\(i)," }} }} }} }}.frame(width: 300, height: 200)
            }}
            "##
        );
        let more: &[Act] = if stack.starts_with("Lazy") { &[] } else { &[TAB, Rest] };
        let acts = joined(&[
            &[Rest], &[TAB; 9], &[key("enter"), Rest, turned(-60.), turned(-90.), Rest, key("enter"), TAB, Rest, turned(40.)], &[BACK; 4],
            &[key("space"), Call("more"), Rest, TAB, Rest, Click(200., 120.), Rest], more,
        ]);
        (page, acts)
    });
    compare_keys("testTheFocusMovesAListThatRustScrolls", &pages.each_ref().map(|(page, acts)| (&page[..], &acts[..], 0)));
}

#[test]
fn a_press_on_a_field_takes_the_focus_from_a_button() {
    let page = r##"
        state log = ""
        state draft = "Hello"
        VStack(spacing: 10) {
            Text("Button").padding(8).background("#ffcc88").onTap { log = log + "b" }
            TextField("Message", text: $draft).frame(width: 300, height: 36)
            TimePicker(time: ["hours": 9, "minutes": 30]).frame(width: 120, height: 30)
            Text(log + draft).frame(width: 300, height: 20)
        }
    "##;
    let field = Click(200., 107.);
    compare_keys("testAPressOnAFieldOfARustPageTakesTheFocusFromAButton", &[
        (page, &[Rest, field, Do(|page| assert!(page.editor().is_some())), Type("x"), Rest], 0),
        (page, &[Rest, TAB, Rest, key("space"), field, Rest, Type("x"), Rest, Type("x"), Rest], 0),
        (page, &[Rest, TAB, Rest, Click(180., 150.), Rest, Rest], 0),
    ]);
}

fn compare_profile(name: &str, avatars: &[&str], acts: &[Act], pictures: &[usize], bar_lags: Option<usize>) {
    let _guard = exclusive();
    let mut known = known(name).into_iter();
    for avatar in avatars {
        let source = format!(
            r##"
            state taps = 0
            state log = ""
            ZStack(alignment: .topLeading) {{
                ScrollView {{
                    VStack(spacing: 0) {{
                        Rect().fill("#e8e8f8").frame(width: 300, height: 180)
                        for i in range(60) key i {{ Text("Row \(i)").padding(6).frame(width: 300, height: 30).background(i % 2 == 0 ? "#dde4ff" : "#ffeedd").onTap {{ log = log + "\(i)," }} }}
                    }}
                }}.frame(width: 300, height: 400)
                Rect().fill("#4080ff").frame(width: 80, height: 80){avatar}.offset(x: 110, y: 60)
                    .scrollPath(offset: 0, at: [-300, 0, 150], x: [90, 110, 12], y: [80, 60, 8], scale: [1.5, 1, 0.4], opacity: [1, 1, 0.5]).onTap {{ taps = taps + 1 }}
                for k in range(3) key k {{
                    Circle().fill("#ff8800").frame(width: 14, height: 14).offset(x: 60 + k * 70, y: 150)
                        .scrollPath(offset: 0, at: [0, 100], x: [60 + k * 70, 150], y: [150, 20 + k * 6], opacity: [1, 0])
                }}
            }}
            "##
        );
        let run = Run { source: &source, names: &["taps", "log"], state: vec![], size: LIST, flags: SHARP, rolls: false };
        for &steps in pictures.iter().chain([&acts.len()]) {
            let keeps = if bar_lags == Some(steps) { Keeps::AllButBar } else { Keeps::All };
            run.compare(&mut known, &acts[..steps], &[], keeps, &format!("profile{avatar}"));
        }
    }
    assert!(known.next().is_none());
}

const ROUND: &str = ".cornerRadius(40)";

#[test]
fn a_profile_whose_avatar_and_orbit_follow_the_list_scrolls_and_glides() {
    let long = rests::<40>();
    let acts = joined(&[
        &[Rest, wheel(-30.), wheel(-45.), wheel(-60.), Rest, wheel(-400.), wheel(-2000.), Rest, wheel(500.), wheel(900.), Rest], &long,
        &[wheel(-70.), wheel(-50.), Lift, Glide(-65.), Glide(-50.), Glide(-40.), Glide(-30.)], &long,
    ]);
    compare_profile("testAProfileWhoseAvatarAndOrbitFollowTheListScrollsAndGlidesInRustAsInSwift", &[ROUND], &acts, &[2, 3, 4, 5, 8, 11, 12, 20], None);
}

#[test]
fn a_profile_pulled_past_the_top_stretches_the_avatar() {
    let long = rests::<20>();
    let acts = joined(&[
        &[Rest, wheel(9.), wheel(20.), wheel(25.), Rest, Lift], &long, &[wheel(-40.), wheel(30.), wheel(60.), wheel(40.), Lift], &long,
    ]);
    compare_profile("testAProfilePulledPastTheTopStretchesTheAvatarInRustAsInSwift", &[ROUND], &acts, &[2, 3, 4, 5, 6, 10, 26, 30], Some(2));
}

#[test]
fn a_press_on_the_avatar_half_way_down_its_path_hits_it_where_it_is_drawn() {
    const fn hit(x: f64, y: f64) -> [Act; 3] {
        [PressAt([x, y]), ReleaseAt([x, y]), Rest]
    }
    let long = rests::<20>();
    let acts = joined(&[
        &hit(150., 100.), &[wheel(-75.)], &long, &hit(150., 100.), &hit(89., 62.), &hit(150., 100.), &[wheel(-200.)], &long, &hit(40., 20.), &hit(150., 200.),
        &[wheel(300.)], &long, &hit(150., 100.),
    ]);
    compare_profile("testAPressOnTheAvatarHalfWayDownItsPathHitsItWhereRustDrawsIt", &["", ROUND], &acts, &[3, 5, 24, 28, 32, 35], None);
}
