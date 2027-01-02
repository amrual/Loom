#![forbid(unsafe_code)]

use loom_gpui::runtime_render::DesktopMeasurer;
use loom_gpui::program::{self, Anchor, Call, Document, FunctionKind, Glass, Input, MenuAnswer, MenuPage, MenuRow, MenuRows, Mouse, Note, OwnModels, Page, PictureSource, Program};
use loom_tools::{
    Record, Value,
    driver::{
        loading::fixture_steps,
        models::read_models,
        options::{self, Button, Options, Step, USAGE},
    },
    protocol::Fields,
    runner::{
        answers::{self, Cursors, Reply},
        elements::Reader,
        live::{Live, Palette},
        menus::{self, Menu},
        nearby,
        values::with_inputs,
    },
};
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet, HashSet},
    io::Write,
    path::{Path, PathBuf},
    process::ExitCode,
    rc::Rc,
    sync::Mutex,
};

const MOST_STEPS: usize = 1 << 16;

fn warn(text: &str) {
    let _ = writeln!(std::io::stderr(), "LoomDesktop: {text}");
}

fn quoted(text: &str) -> String {
    let mut shown = String::from("\"");
    for character in text.chars() {
        match character {
            '\\' => shown.push_str("\\\\"),
            '"' => shown.push_str("\\\""),
            '\n' => shown.push_str("\\n"),
            '\r' => shown.push_str("\\r"),
            '\t' => shown.push_str("\\t"),
            '\0' => shown.push_str("\\0"),
            character => shown.push(character),
        }
    }
    shown.push('"');
    shown
}

fn told(note: &Note<'_>) -> String {
    match note {
        Note::Copied(text) => format!("copied {}", quoted(text)),
        Note::Field { session, text, selection: [anchor, caret], marked, undo, caret: [x, y, width, height] } => {
            let text = text.map_or_else(|| "secure".to_owned(), quoted);
            let marked = marked.map_or_else(|| "none".to_owned(), |[from, to]| format!("{from}..{to}"));
            format!("field {session} {text} selection {anchor}..{caret} marked {marked} undo {undo} caret {x:?} {y:?} {width:?} {height:?}")
        }
    }
}

fn value(input: &Input<'_>) -> Value {
    match *input {
        Input::Null | Input::Rows(_) => Value::Null,
        Input::Bool(value) => Value::Bool(value),
        Input::Int(value) => Value::Int(value),
        Input::Double(value) => Value::Double(value),
        Input::Text(text) => Value::string(text),
        Input::List(items) => Value::list(items.iter().map(value).collect()),
        Input::Record(fields) => Value::Record(Record::from_pairs(fields.iter().map(|(name, field)| ((*name).into(), value(field))))),
    }
}

fn kind(kind: FunctionKind) -> answers::FunctionKind {
    match kind {
        FunctionKind::Source => answers::FunctionKind::Source,
        FunctionKind::Async => answers::FunctionKind::Async,
        _ => answers::FunctionKind::Action,
    }
}

#[derive(Default)]
struct Talk {
    is_verbose: bool,
    is_window: bool,
    seen: RefCell<HashSet<String>>,
    traced: RefCell<String>,
    problem: RefCell<Option<String>>,
}

impl Talk {
    fn note(&self, text: String) {
        if self.is_verbose && !self.seen.borrow().contains(&text) {
            warn(&text);
            self.seen.borrow_mut().insert(text);
        }
    }

    fn trace(&self, text: String) {
        if self.is_verbose && *self.traced.borrow() != text {
            warn(&text);
            self.traced.replace(text);
        }
    }

    fn fail(&self, problem: String) {
        if self.is_window {
            warn(&problem);
        } else {
            self.problem.borrow_mut().get_or_insert(problem);
        }
    }
}

struct Rows(Rc<Menu>);

impl MenuRows for Rows {
    fn rows(&self, level: u64) -> Vec<MenuRow> {
        self.0.rows(level)
    }

    fn show(&self, level: u64, work: &mut dyn FnMut(Input<'_>)) {
        let _ = with_inputs(&[&self.0.shown(level)], |rows| {
            work(rows[0]);
            Ok(())
        });
    }

    fn picks(&self, level: u64, row: usize) -> bool {
        self.0.picks(level, row)
    }
}

enum Answers {
    Handlers { picked: String, hovered: Option<String>, slid: Option<String>, more: Option<String>, closed: Option<String> },
    Awaited(Call),
}

struct Opened {
    menu: Rc<Menu>,
    answers: Answers,
}

fn handler(value: &Value) -> Option<String> {
    value.as_str().filter(|name| !name.is_empty()).map(str::to_owned)
}

struct Desktop {
    opened: Option<Opened>,
    pictures: Rc<dyn Fn(bool) -> PictureSource>,
    own: PictureSource,
    talk: Rc<Talk>,
    scripts: &'static BTreeMap<String, Value>,
    cursors: Cursors,
    update: Vec<(&'static str, Input<'static>)>,
    palettes: Option<Rc<[Palette; 2]>>,
}

impl Desktop {
    fn open_menu(&mut self, page: &Page, call: Call, args: &[Value]) -> Result<(), String> {
        let is_awaited = call.kind() == FunctionKind::Async;
        let (items, options) = if is_awaited { (args.first(), None) } else { (args.get(1), args.get(3)) };
        let options = options.unwrap_or(&Value::Null);
        self.finish(page, None)?;
        let menu = Menu::read(items.and_then(Value::as_list).unwrap_or_default(), &|name| (self.own)(name).is_some());
        menu.notes.iter().for_each(|note| self.talk.note(note.clone()));
        let menu = Rc::new(menu);
        let hovered = args.get(2).and_then(handler).filter(|_| !is_awaited);
        let side = |name: &str| options.field(name).as_finite_double().unwrap_or(0.);
        let anchor = options.field("trailingAnchor").as_str().filter(|id| !id.is_empty());
        let anchor = anchor.map(|id| Anchor { id, x: side("anchorX"), y: side("anchorY") });
        if !page.open_menu(Rc::new(Rows(menu.clone())), anchor, hovered.is_some())? {
            return if is_awaited { give(page, call, false, &Value::Null) } else { Ok(()) };
        }
        let option = |name: &str| handler(options.field(name));
        let answers = if is_awaited {
            Answers::Awaited(call)
        } else {
            let picked = args.first().map(Value::text).unwrap_or_default();
            Answers::Handlers { picked, hovered, slid: option("slide"), more: option("more"), closed: option("close") }
        };
        self.opened = Some(Opened { menu, answers });
        option("open").filter(|_| !is_awaited).map_or(Ok(()), |name| handle(page, &name, &[]).map(drop))
    }

    fn update_menu(&mut self, page: &Page, args: &[Value]) {
        let (Some(opened), Some(items)) = (&mut self.opened, args.first().and_then(Value::as_list)) else { return };
        let menu = Rc::new(opened.menu.updated(items, &|name| (self.own)(name).is_some()));
        opened.menu = menu.clone();
        page.update_menu(Rc::new(Rows(menu)));
    }

    fn finish(&mut self, page: &Page, value: Option<Value>) -> Result<(), String> {
        match self.opened.take().map(|opened| opened.answers) {
            None => Ok(()),
            Some(Answers::Awaited(call)) => give(page, call, false, &value.unwrap_or(Value::Null)),
            Some(Answers::Handlers { picked, closed, .. }) => {
                if let Some(value) = value {
                    handle(page, &picked, &[value])?;
                }
                closed.map_or(Ok(()), |closed| handle(page, &closed, &[]).map(drop))
            }
        }
    }

    fn follow_menu(&mut self, page: &Page, answer: MenuAnswer<'_>) -> Result<(), String> {
        let Some(Opened { menu, answers }) = &self.opened else { return Ok(()) };
        let send = |name: &Option<String>, value: Value| name.as_ref().map_or(Ok(()), |name| handle(page, name, &[value]).map(drop));
        match (answer, answers) {
            (MenuAnswer::Picked { level, row }, _) => {
                let id = menu.id(level, row);
                self.finish(page, Some(id))
            }
            (MenuAnswer::Tile(id), _) => self.finish(page, Some(value(&id))),
            (MenuAnswer::Closed, _) => self.finish(page, None),
            (MenuAnswer::Hovered { level, row }, Answers::Handlers { hovered, .. }) => send(hovered, menu.id(level, row)),
            (MenuAnswer::More(level), Answers::Handlers { more, .. }) => send(more, menu.level_id(level)),
            (MenuAnswer::Slid([id, change, moved, is_final]), _) => {
                let [id, moved, is_final] = [id, moved, is_final].map(value);
                match answers {
                    Answers::Handlers { slid: Some(slid), .. } => handle(page, slid, &[id, moved, is_final]).map(drop),
                    _ => handler(&value(change)).map_or(Ok(()), |change| handle(page, &change, &[moved, is_final]).map(drop)),
                }
            }
            _ => Ok(()),
        }
    }

    fn answer(&mut self, page: &Page, call: Call, name: &str, args: &[Value]) -> Result<(), String> {
        let script = self.scripts.get(name);
        if name == "theme.components" && script.is_none() {
            let shown = page.theme().map(|theme| answers::components(&theme, args.first().unwrap_or(&Value::Null)));
            return give(page, call, false, &shown.unwrap_or(Value::Null));
        }
        if script.is_none() && name != "time.sleep" {
            self.talk.note(format!("mock call: {name}"));
        }
        let script = self.cursors.choose(script, name, args)?;
        for Reply { delay, handler, failed, value } in answers::replies(kind(call.kind()), name, args, script)? {
            let send = move |page: &Page| match &handler {
                Some(handler) => handle(page, handler, value.as_list().unwrap_or_default()).map(drop),
                None => give(page, call, failed, &value),
            };
            match delay {
                None => send(page)?,
                Some(millis) => {
                    let talk = self.talk.clone();
                    page.after(millis / 1000., move |page| _ = send(page).map_err(|problem| talk.fail(problem)));
                }
            }
        }
        Ok(())
    }
}

fn give(page: &Page, call: Call, failed: bool, value: &Value) -> Result<(), String> {
    with_inputs(&[value], |values| {
        page.answer(call, if failed { Err(values[0]) } else { Ok(values[0]) });
        Ok(())
    })
}

fn handle(page: &Page, name: &str, args: &[Value]) -> Result<bool, String> {
    with_inputs(&args.iter().collect::<Vec<_>>(), |args| Ok(page.handle(name, args)))
}

impl Program for Desktop {
    fn opened(&mut self, page: &Page) {
        for (name, value) in std::mem::take(&mut self.update) {
            page.set(name, value);
        }
    }

    fn darkened(&mut self, page: &Page, is_dark: bool) {
        if let Some(palettes) = &self.palettes {
            self.own = (self.pictures)(is_dark);
            page.wear(is_dark, &palettes[usize::from(is_dark)], self.own.clone());
        }
    }

    fn note(&mut self, note: Note<'_>) {
        match note {
            _ if !self.talk.is_verbose => (),
            Note::Copied(_) => self.talk.note(told(&note)),
            Note::Field { .. } => self.talk.trace(told(&note)),
        }
    }

    fn menu(&mut self, page: &Page, answer: MenuAnswer<'_>) {
        if let Err(problem) = self.follow_menu(page, answer) {
            self.talk.fail(problem);
        }
    }

    fn drawn(&mut self, page: &Page) {
        if self.talk.is_verbose {
            page.read(|page| page.layout.theme.missing_colors().for_each(|name| missing("color", name)));
        }
    }

    fn event(&mut self, _: &Page, name: &str, args: &[Input<'_>]) {
        let args = args.iter().map(|arg| value(arg).text()).collect::<Vec<_>>();
        self.talk.note(format!("event {name}({})", args.join(", ")));
    }

    fn call(&mut self, page: &Page, call: Call, name: &str, args: &[Input<'_>]) {
        let args = args.iter().map(value).collect::<Vec<_>>();
        let flag = args.get(1).is_some_and(Value::is_truthy);
        match (name, args.first().and_then(Value::as_str)) {
            ("ui.focus", Some(id)) => page.focus_field(id, flag),
            ("ui.unfocus", _) => page.end_typing(),
            ("ui.shake", Some(id)) => page.shake(id, false, flag),
            ("ui.shakeWhole", Some(id)) => page.shake(id, true, false),
            ("ui.pass", _) => (),
            ("ui.menuUpdate", _) => self.update_menu(page, &args),
            ("ui.menu", _) => {
                if let Err(problem) = self.open_menu(page, call, &args) {
                    self.talk.fail(problem);
                }
            }
            _ => {
                if let Err(problem) = self.answer(page, call, name, &args) {
                    self.talk.fail(problem);
                }
            }
        }
    }
}

struct Hands {
    steps: Vec<Step>,
    played: Option<f64>,
    element: Option<String>,
    shown: Option<Result<[f64; 4], String>>,
    elements: Reader,
    measurer: Option<DesktopMeasurer>,
    tree: Option<String>,
    talk: Rc<Talk>,
}

fn found<T>(answer: Option<Result<T, String>>) -> Result<T, String> {
    answer.unwrap_or_else(|| Err("the page is closed".into()))
}

impl Hands {
    fn perform(&mut self, index: usize, page: &Page) -> Result<(), String> {
        let key = |name: &str, is_known: bool| {
            if !is_known {
                warn(&format!("unknown key {name}"));
            }
        };
        match &self.steps[index] {
            Step::Click(at) => page.click(*at, false),
            Step::Menu(at) => page.click(*at, true),
            Step::Tap(id) => {
                let at = found(page.with(|page| self.elements.tap_point(page, id))).map_err(|reason| format!("cannot tap #{id}: {reason}"))?;
                page.click(at, false);
            }
            Step::Select { from, to, clicks } => {
                for (mouse, at) in [(Mouse::Moved, from), (Mouse::Pressed, from), (Mouse::Dragged, to), (Mouse::Released, to)] {
                    page.mouse(mouse, *at, false, *clicks);
                }
            }
            Step::Mouse(button, at) => {
                if *button == Button::Down {
                    page.mouse(Mouse::Moved, *at, false, 1);
                }
                let mouse = match button {
                    Button::Down => Mouse::Pressed,
                    Button::Drag => Mouse::Dragged,
                    Button::Up => Mouse::Released,
                };
                page.mouse(mouse, *at, false, 1);
            }
            Step::Hover(at) => page.mouse(Mouse::Moved, *at, false, 1),
            Step::Scroll([x, y, dx, dy]) => page.wheel_by([*x, *y], [*dx, *dy]),
            Step::Swipe([x, y, dx]) => page.swipe([*x, *y], *dx),
            Step::Pinch([x, y, scale]) => page.zoom([*x, *y], *scale),
            Step::Type(text) => program::characters(text).for_each(|character| page.type_character(character)),
            Step::Preedit(text, selected) => page.compose(text, *selected),
            Step::Commit(text) => page.commit(text),
            Step::Key(name) => key(name, page.press_key(name, false)),
            Step::KeyDown(name) => key(name, page.press_key(name, true)),
            Step::KeyUp(name) => key(name, page.lift_key(name)),
            Step::Handle(name, args) => {
                if !handle(page, name, args)? {
                    return Err(format!("unknown handler {name}"));
                }
            }
            Step::Fill(id, text) => {
                if !page.fill(id, text) {
                    return Err(format!("cannot type into #{id}"));
                }
            }
            Step::ScrollFirst(distance) => page.scroll_first(*distance),
            Step::Files { at, paths, is_released } => page.drop_files(*at, paths, *is_released),
            Step::Wait(seconds) => {
                let left = self.played.take().unwrap_or(*seconds);
                let passed = page.play(left);
                if left - passed > 0. && self.steps.len() < MOST_STEPS {
                    self.played = Some(left - passed);
                    self.steps.insert(index + 1, Step::Wait(left - passed));
                }
            }
        }
        Ok(())
    }

    fn step(&mut self, index: usize, page: &Page) -> bool {
        if index >= self.steps.len() {
            self.shown = self.element.as_deref().map(|id| found(page.with(|page| self.elements.visible(page, id))).map(|frame| [frame.x, frame.y, frame.width, frame.height]));
            if let Some(measurer) = &mut self.measurer {
                match found(page.with(|page| self.elements.tree(page, measurer))) {
                    Ok(tree) => self.tree = Some(tree),
                    Err(problem) => self.talk.fail(problem),
                }
            }
            return index == self.steps.len() && (index > 0 || self.measurer.is_some());
        }
        if let Err(problem) = self.perform(index, page) {
            self.talk.fail(problem);
        }
        true
    }
}

fn usual_screen() -> Option<PathBuf> {
    let program = std::env::current_exe().ok()?.canonicalize().ok()?;
    program.ancestors().skip(1).map(|folder| folder.join("demo/welcome.loom")).find(|page| page.exists())
}

struct Ready {
    options: Options,
    live: Live,
    title: String,
    size: [f64; 2],
    steps: Vec<Step>,
    models: OwnModels,
    sounds: Option<u64>,
}

fn sounds(options: &Options, file: &Path) -> Result<Option<u64>, String> {
    if let Some(path) = &options.sounds {
        return program::open_sounds(path, false, options.shot.is_none()).map(Some);
    }
    let found = nearby(file, "sounds/sounds.json").map(|path| program::open_sounds(&path, true, options.shot.is_none()));
    Ok(found.and_then(|files| files.map_err(|problem| warn(&problem)).ok()))
}

fn missing(kind: &str, name: &str) {
    static SEEN: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());
    let text = format!("missing {kind}: {name}");
    if SEEN.lock().is_ok_and(|mut seen| seen.insert(text.clone())) {
        warn(&text);
    }
}

fn load(mut options: Options) -> Result<Ready, String> {
    if options.screen.is_none() {
        options.screen = usual_screen();
    }
    let models = options.models.as_deref().map(read_models).transpose()?.unwrap_or_default();
    let mut loaded = options.load()?;
    loaded.missing = options.is_verbose.then_some(missing);
    options.is_dark = options.shot.is_none() && program::system().is_dark;
    loaded.warnings.iter().for_each(|problem| warn(problem));
    let sounds = sounds(&options, &loaded.file)?;
    let mut steps = if options.is_fixture { fixture_steps(&loaded.scenario)? } else { Vec::new() };
    steps.append(&mut options.steps);
    let (title, size) = (loaded.title.clone(), loaded.size);
    loom_gpui::set_bare_fields(options.prelude.as_deref().and_then(Path::parent).is_some_and(|root| root.join("TelegramLibraries.json").is_file()));
    let mut measurer = DesktopMeasurer::new(options.scale);
    let mut live = loaded.open(&options, &mut measurer)?;
    if options.is_fixture {
        live.update.clear();
    }
    Ok(Ready { options, live, title, size, steps, models, sounds })
}

fn cut([x, y, width, height]: [f64; 4], scale: f64, (most_x, most_y): (u32, u32)) -> Option<[u32; 4]> {
    let edge = |side: f64, round: fn(f64) -> f64, most: u32| {
        let (pixels, near) = (side * scale, (side * scale).round());
        (if (pixels - near).abs() < 0.001 { near } else { round(pixels) }).clamp(0., most.into()) as u32
    };
    let (left, top) = (edge(x, f64::floor, most_x), edge(y, f64::floor, most_y));
    let (right, bottom) = (edge(x + width, f64::ceil, most_x), edge(y + height, f64::ceil, most_y));
    (right > left && bottom > top).then(|| [left, top, right - left, bottom - top])
}

fn run(options: Options) -> Result<(), String> {
    if options.asks_help {
        println!("{USAGE}");
        return Ok(());
    }
    let Ready { options, live, title, size, steps, models, sounds } = load(options)?;
    let size = size.map(|side| side as f32);
    let talk = Rc::new(Talk { is_verbose: options.is_verbose, is_window: options.shot.is_none(), ..Talk::default() });
    let place = options.place.filter(|_| !options.has_own_size).map(|path| (path, options.is_verbose));
    let own = (live.pictures)(live.is_dark);
    let document = Document {
        bytes: live.bytes,
        trust: live.trust,
        is_dark: live.is_dark,
        is_right_to_left: live.is_right_to_left,
        is_fixture: options.is_fixture,
        background: options.background.as_deref(),
        glass: options.glass.map(|glass| match glass {
            options::Glass::Gpui => Glass::Gpui,
            options::Glass::Flat => Glass::Flat,
        }),
        state: &live.state,
        functions: &live.functions,
        environment: live.environment,
        pictures: own.clone(),
        models,
        sounds,
        fonts: live.fonts,
        menu: Some(MenuPage { bytes: menus::chrome()?.into(), environment: live.menu }),
        checks_words: !options.is_fixture && (options.shot.is_none() || std::env::var_os("DICPATH").is_some()),
    };
    let desktop = Desktop { opened: None, own, pictures: live.pictures, talk: talk.clone(), scripts: live.scripts, cursors: Cursors::default(), update: live.update, palettes: live.palettes };
    let Some(shot) = &options.shot else {
        if let Some(least) = options.least_size {
            program::keep_larger(least.map(|side| side as f32));
        }
        return program::open(document, &title, size, place, desktop);
    };
    let mut hands = Hands { steps, played: None, element: options.element.clone(), shown: None, elements: live.elements, measurer: options.tree.as_ref().map(|_| DesktopMeasurer::new(options.scale)), tree: None, talk: talk.clone() };
    let mut picture = program::picture(document, size, options.scale as f32, desktop, |index, page| hands.step(index as usize, page))?;
    if let Some(problem) = talk.problem.take() {
        return Err(problem);
    }
    if let (Some(file), Some(tree)) = (&options.tree, hands.tree.take()) {
        std::fs::write(file, tree).map_err(|error| format!("{}: {error}", file.display()))?;
    }
    if let (Some(id), Some(shown)) = (&options.element, hands.shown.take()) {
        let problem = |reason: &str| format!("cannot save a picture of #{id}: {reason}");
        let [x, y, width, height] = cut(shown.map_err(|reason| problem(&reason))?, options.scale, picture.dimensions()).ok_or_else(|| problem("it has no visible pixels"))?;
        picture = image::imageops::crop_imm(&picture, x, y, width, height).to_image();
    }
    picture.save(shot).map_err(|error| format!("{}: {error}", shot.display()))
}

fn main() -> ExitCode {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    let options = Options::parse(&args);
    if let Ok(Options { spell: Some(text), is_verbose, .. }) = &options {
        return ExitCode::from(program::spell(text, *is_verbose) as u8);
    }
    match options.and_then(run) {
        Ok(()) => ExitCode::SUCCESS,
        Err(problem) => {
            warn(&problem);
            ExitCode::FAILURE
        }
    }
}
