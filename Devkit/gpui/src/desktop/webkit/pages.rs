use super::{
    events::{Event, Json, LoomWebkitEventKind as Kind, Parts, event, tell},
    lock,
};
use crate::desktop::{
    media::{loom_image_close, loom_image_create, show_page},
    panes, window,
};
use futures::{
    StreamExt,
    channel::mpsc::{UnboundedSender, unbounded},
};
use gpui::App;
use safer_ffi::prelude::*;
use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, HashMap, VecDeque},
    fmt::Write,
    sync::{Mutex, mpsc::Sender},
};

const STEP: f64 = 40.;
const BUTTONS: [u32; 4] = [1, 3, 2, 8];

#[derive_ReprC]
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LoomWebkitInputKind {
    Move,
    Press,
    Release,
    Wheel,
}

#[derive_ReprC]
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LoomWebkitInput {
    pub kind: LoomWebkitInputKind,
    pub x: f64,
    pub y: f64,
    pub dx: f64,
    pub dy: f64,
    pub button: u32,
    pub clicks: u32,
    pub modifiers: u32,
}

pub enum Arrived {
    Text(u64, String),
    Failed(u32, u64),
    Ended(u64),
}

#[derive(Default)]
pub struct Queue {
    items: VecDeque<Arrived>,
    waiting: bool,
}

#[derive(Default)]
pub struct Sheet {
    pub size: (u32, u32),
    pub bgra: Vec<u8>,
    pub fresh: bool,
}

pub struct Run {
    pub number: u64,
    pub commands: Sender<String>,
    pub sheets: HashMap<u32, Sheet>,
}

enum Menu {
    Options(usize),
    Paste(i64),
}

struct Page {
    run: u64,
    ended: bool,
    awaiting: bool,
    attempt: u64,
    menu: Option<(u32, Menu)>,
    questions: HashMap<u32, i64>,
    held: Option<u32>,
    picture: u32,
}

pub static RUN: Mutex<Option<Run>> = Mutex::new(None);
pub static QUEUE: Mutex<Queue> = Mutex::new(Queue { items: VecDeque::new(), waiting: false });
static FRAMES: Mutex<Option<UnboundedSender<()>>> = Mutex::new(None);

thread_local! {
    static PAGES: RefCell<BTreeMap<u32, Page>> = const { RefCell::new(BTreeMap::new()) };
    static LAST: Cell<(u32, u32)> = const { Cell::new((0, 0)) };
    static FOCUS: Cell<Option<(u32, u32)>> = const { Cell::new(None) };
    static HELD: Cell<Option<u32>> = const { Cell::new(None) };
}

fn wait(queue: &mut Queue) -> bool {
    !std::mem::replace(&mut queue.waiting, true)
}

pub fn arrive(item: Arrived) {
    let asks = {
        let mut queue = lock(&QUEUE);
        if let Arrived::Ended(run) = item {
            queue.items.retain(|item| !matches!(item, Arrived::Text(of, _) if *of == run));
        }
        queue.items.push_back(item);
        wait(&mut queue)
    };
    if asks {
        tell(Event::default());
    }
}

pub fn drawn() {
    if lock(&FRAMES).as_ref().is_some_and(|frames| frames.unbounded_send(()).is_ok()) {
        return;
    }
    let asks = wait(&mut lock(&QUEUE));
    if asks {
        tell(Event::default());
    }
}

pub fn watch(cx: &mut App) {
    let (send, mut frames) = unbounded();
    *lock(&FRAMES) = Some(send);
    cx.spawn(async move |cx| {
        while frames.next().await.is_some() {
            while frames.try_recv().is_ok() {}
            panes::enter_front();
            if !draw() {
                continue;
            }
            panes::share_requests();
            cx.update(|cx| {
                for handle in panes::windows() {
                    let _ = handle.update(cx, |_, window, cx| {
                        panes::enter(window);
                        window::settle(window, cx);
                    });
                }
            });
        }
    })
    .detach();
}

fn live(page: &Page) -> bool {
    lock(&RUN).as_ref().is_some_and(|run| run.number == page.run)
}

fn push(page: Option<u32>, action: &str, rest: &str) -> bool {
    let run = lock(&RUN);
    let Some(run) = run.as_ref() else { return false };
    let mut command = format!("{{\"do\":\"{action}\",\"page\":{}", page.unwrap_or(0));
    if !rest.is_empty() {
        let _ = write!(command, ",{rest}");
    }
    command.push('}');
    super::command_length(command.len()).is_some() && run.commands.send(command).is_ok()
}

fn members(values: &str) -> Option<&str> {
    let inside = values.trim().strip_prefix('{')?.strip_suffix('}')?;
    Some(inside.trim())
}

fn joined(first: String, rest: &str) -> String {
    if rest.is_empty() { first } else { format!("{first},{rest}") }
}

fn ticket() -> u32 {
    let (page, ticket) = LAST.get();
    let next = ticket.checked_add(1).unwrap_or(1);
    LAST.set((page, next));
    next
}

fn hold(page: u32, on: bool) {
    if on {
        HELD.set(Some(page));
    } else if HELD.get() == Some(page) {
        HELD.set(None);
    }
}

fn unfocus(page: u32) {
    if FOCUS.get().is_some_and(|(_, focused)| focused == page) {
        FOCUS.set(None);
    }
}

impl Page {
    fn push(&self, id: u32, action: &str, rest: &str) -> bool {
        live(self) && push(Some(id), action, rest)
    }

    fn dismiss(&mut self, id: u32) {
        if let Some((_, Menu::Paste(question))) = self.menu.take() {
            self.push(id, "answer", &format!("\"question\":{question},\"value\":false"));
        }
        hold(id, false);
    }

    fn end(&mut self, id: u32) {
        self.ended = true;
        self.dismiss(id);
        self.held = None;
        unfocus(id);
    }

    fn offer(&mut self, id: u32, menu: Menu) -> u32 {
        self.dismiss(id);
        let ticket = ticket();
        self.menu = Some((ticket, menu));
        hold(id, true);
        ticket
    }

    fn hear(&mut self, id: u32, name: &str, values: &Parts) -> Option<Event> {
        if name == "started" {
            (self.ended, self.awaiting) = (false, false);
        }
        if self.ended || self.awaiting && name == "progress" {
            return None;
        }
        let question = values.get("question").and_then(Json::whole);
        let mut event = event(name, id, values)?;
        match event.kind {
            Kind::Ended => self.end(id),
            Kind::Options if event.options.is_empty() => self.dismiss(id),
            Kind::Options => event.ticket = self.offer(id, Menu::Options(event.options.len())),
            Kind::Paste => event.ticket = self.offer(id, Menu::Paste(question.unwrap_or_default())),
            _ => {
                if let Some(question) = question {
                    event.ticket = ticket();
                    self.questions.insert(event.ticket, question);
                }
            }
        }
        Some(event)
    }

    fn answer(&mut self, id: u32, ticket: u32, values: &str) -> bool {
        if let Some((_, menu)) = self.menu.take_if(|(open, _)| *open == ticket) {
            hold(id, false);
            let chosen = Parts::read(values);
            let index = chosen.as_ref().and_then(|chosen| chosen.get("index")?.whole()).and_then(|index| usize::try_from(index).ok());
            let text = chosen.as_ref().and_then(|chosen| chosen.get("text")).map_or_else(|| "\"\"".to_owned(), Json::source);
            return match (menu, index) {
                (Menu::Options(count), Some(index)) if index < count => self.push(id, "choose", &format!("\"index\":{index},\"text\":{text}")),
                (Menu::Options(_), _) => self.push(id, "choose", ""),
                (Menu::Paste(question), Some(0)) => self.push(id, "answer", &format!("\"question\":{question},\"value\":{text}")),
                (Menu::Paste(question), _) => self.push(id, "answer", &format!("\"question\":{question},\"value\":false")),
            };
        }
        let Some(question) = self.questions.remove(&ticket) else { return false };
        members(values).is_some_and(|rest| self.push(id, "answer", &joined(format!("\"question\":{question}"), rest)))
    }

    fn send(&mut self, id: u32, action: &str, ticket: u32, values: &str) -> bool {
        let Some(rest) = members(values) else { return false };
        match action {
            "answer" => self.answer(id, ticket, values),
            "load" | "reload" | "go" => {
                self.awaiting = true;
                self.dismiss(id);
                self.attempt += u64::from(action == "load");
                let sent = self.push(id, action, rest);
                self.ended &= !sent;
                sent
            }
            "run" | "call" | "find" => !self.ended && self.push(id, action, &joined(format!("\"call\":{ticket}"), rest)),
            "hide" => {
                self.held = None;
                self.push(id, action, rest)
            }
            _ => self.push(id, action, rest),
        }
    }

    fn input(&mut self, id: u32, input: LoomWebkitInput) -> bool {
        let LoomWebkitInput { kind, x, y, dx, dy, button, clicks, modifiers } = input;
        if ![x, y, dx, dy].iter().all(|part| part.is_finite()) {
            return false;
        }
        let modifiers = modifiers & 15;
        if kind == LoomWebkitInputKind::Wheel {
            let (dx, dy) = (-dx / STEP, -dy / STEP);
            return self.push(id, "wheel", &format!("\"x\":{x},\"y\":{y},\"dx\":{dx},\"dy\":{dy},\"modifiers\":{modifiers}"));
        }
        if kind == LoomWebkitInputKind::Press {
            self.held = Some(BUTTONS.get(button as usize).copied().unwrap_or(1));
        }
        let (button, held) = (self.held.unwrap_or(1), self.held.is_some());
        if kind == LoomWebkitInputKind::Release {
            self.held = None;
        }
        let kind = kind as u32;
        self.push(id, "pointer", &format!("\"kind\":{kind},\"x\":{x},\"y\":{y},\"clicks\":{clicks},\"modifiers\":{modifiers},\"button\":{button},\"held\":{held}"))
    }
}

fn with<T>(id: u32, change: impl FnOnce(&mut Page) -> T) -> Option<T> {
    PAGES.with_borrow_mut(|pages| pages.get_mut(&id).map(change))
}

pub fn focused() -> Option<u32> {
    FOCUS.get().filter(|(window, page)| *window == panes::current() && HELD.get() != Some(*page)).map(|(_, page)| page)
}

pub fn hears_keys(page: u32) -> bool {
    with(page, |page| !page.ended) == Some(true)
}

pub fn draw() -> bool {
    let fresh: Vec<_> = lock(&RUN).as_mut().map_or_else(Vec::new, |run| {
        let sheets = run.sheets.iter_mut();
        sheets.filter_map(|(id, sheet)| std::mem::take(&mut sheet.fresh).then(|| (*id, sheet.size, sheet.bgra.clone()))).collect()
    });
    let mut changed = false;
    for (id, size, bgra) in fresh {
        let Some((picture, is_new)) = with(id, |page| {
            let is_new = page.picture == 0;
            if is_new {
                page.picture = loom_image_create();
            }
            (page.picture, is_new)
        }) else {
            continue;
        };
        if is_new {
            tell(Event { code: picture, ..Event::new(Kind::Picture, id) });
        }
        if show_page(picture, size, bgra) {
            window::redraw_from_host(31);
            changed = true;
        }
        with(id, |page| page.push(id, "shown", ""));
    }
    changed
}

fn end_run(run: u64) {
    let ended: Vec<_> = PAGES.with_borrow_mut(|pages| {
        let open = pages.iter_mut().filter(|(_, page)| page.run == run && !page.ended);
        open.map(|(id, page)| {
            page.end(*id);
            *id
        })
        .collect()
    });
    for id in ended {
        if with(id, |_| ()).is_some() {
            tell(Event::new(Kind::Ended, id));
        }
    }
}

fn abandon(id: u32, attempt: u64) {
    let Some(was_ended) = with(id, |page| {
        (page.attempt == attempt).then(|| {
            let was_ended = page.ended;
            if !was_ended {
                page.end(id);
            }
            was_ended
        })
    })
    .flatten() else {
        return;
    };
    if !was_ended {
        tell(Event::new(Kind::Ended, id));
    }
    if with(id, |page| page.attempt == attempt) == Some(true) {
        tell(Event::new(Kind::Abandoned, id));
    }
}

fn hear(run: u64, text: &str) {
    let Some(values) = Parts::read(text) else { return };
    let Some(name) = values.text("event") else { return };
    let Some(id) = values.get("page").and_then(Json::whole).and_then(|page| page.try_into().ok()) else { return };
    if let Some(event) = with(id, |page| if page.run == run { page.hear(id, &name, &values) } else { None }).flatten() {
        tell(event);
    }
}

#[ffi_export]
pub fn loom_webkit_receive() {
    lock(&QUEUE).waiting = false;
    draw();
    loop {
        let item = lock(&QUEUE).items.pop_front();
        match item {
            Some(Arrived::Text(run, text)) => hear(run, &text),
            Some(Arrived::Failed(page, attempt)) => abandon(page, attempt),
            Some(Arrived::Ended(run)) => end_run(run),
            None => return,
        }
    }
}

#[ffi_export]
pub fn loom_webkit_open(options: char_p::Ref<'_>) -> u32 {
    let Some(rest) = members(options.to_str()) else { return 0 };
    let (last, ticket) = LAST.get();
    let id = last + 1;
    LAST.set((id, ticket));
    let run = lock(&RUN).as_mut().map(|run| {
        run.sheets.insert(id, Sheet::default());
        run.number
    });
    let Some(run) = run else { return 0 };
    let page = Page { run, ended: false, awaiting: false, attempt: 0, menu: None, questions: HashMap::new(), held: None, picture: 0 };
    if !page.push(id, "open", rest) {
        if let Some(run) = lock(&RUN).as_mut() {
            run.sheets.remove(&id);
        }
        return 0;
    }
    PAGES.with_borrow_mut(|pages| pages.insert(id, page));
    id
}

#[ffi_export]
pub fn loom_webkit_send(page: u32, action: char_p::Ref<'_>, ticket: u32, values: char_p::Ref<'_>) -> bool {
    let (action, values) = (action.to_str(), values.to_str());
    if page == 0 {
        return members(values).is_some_and(|rest| push(None, action, rest));
    }
    let failed = with(page, |state| {
        let sent = state.send(page, action, ticket, values);
        (sent, (!sent && action == "load").then_some(state.attempt))
    });
    let Some((sent, failed)) = failed else { return false };
    if let Some(attempt) = failed {
        arrive(Arrived::Failed(page, attempt));
    }
    sent
}

#[ffi_export]
pub fn loom_webkit_input(page: u32, input: LoomWebkitInput) -> bool {
    with(page, |state| state.input(page, input)).unwrap_or(false)
}

#[ffi_export]
pub fn loom_webkit_focus(page: u32, focused: bool, step: i32) {
    if focused {
        FOCUS.set(Some((panes::current(), page)));
    } else {
        unfocus(page);
    }
    with(page, |state| {
        if !focused {
            state.held = None;
        }
        state.push(page, "focus", &format!("\"value\":{focused}"));
        if step != 0 {
            let modifiers = u32::from(step < 0);
            for down in [true, false] {
                state.push(page, "key", &format!("\"key\":\"tab\",\"text\":\"\",\"modifiers\":{modifiers},\"down\":{down}"));
            }
        }
    });
}

#[ffi_export]
pub fn loom_webkit_close(page: u32) {
    let Some(mut closed) = PAGES.with_borrow_mut(|pages| pages.remove(&page)) else { return };
    closed.dismiss(page);
    closed.push(page, "close", "");
    unfocus(page);
    if let Some(run) = lock(&RUN).as_mut() {
        run.sheets.remove(&page);
    }
    if closed.picture != 0 {
        loom_image_close(closed.picture);
    }
}

#[cfg(test)]
pub mod tests {
    use super::{super::*, *};
    use crate::desktop::media::{loom_image_height, loom_image_width};
    use std::{io::Write as _, sync::mpsc::Receiver};

    pub static ALONE: Mutex<()> = Mutex::new(());
    const SOON: Duration = Duration::from_secs(5);

    struct Helper {
        stream: UnixStream,
        events: Receiver<Event>,
        _alone: Option<MutexGuard<'static, ()>>,
    }

    impl Drop for Helper {
        fn drop(&mut self) {
            self.quit();
        }
    }

    fn connect() -> (UnixStream, Receiver<Event>) {
        let (send, events) = channel();
        listen(Arc::new(move |event| drop(send.send(event))));
        let (stream, ours) = UnixStream::pair().unwrap();
        ours.set_read_timeout(Some(SOON)).unwrap();
        begin(stream, (), |_| {}).unwrap();
        (ours, events)
    }

    fn until(mut holds: impl FnMut() -> bool) {
        let end = std::time::Instant::now() + SOON;
        while !holds() {
            assert!(std::time::Instant::now() < end);
            thread::yield_now();
        }
    }

    fn has_arrived() -> bool {
        lock(&QUEUE).items.iter().any(|item| matches!(item, Arrived::Text(..))) || lock(&RUN).as_ref().is_some_and(|run| run.sheets.values().any(|sheet| sheet.fresh))
    }

    impl Helper {
        fn new() -> Self {
            let alone = lock(&ALONE);
            *lock(&QUEUE) = Queue::default();
            let (stream, events) = connect();
            Self { stream, events, _alone: Some(alone) }
        }

        fn quit(&mut self) {
            let Some(run) = lock(&RUN).as_ref().map(|run| run.number) else { return };
            let _ = self.stream.shutdown(std::net::Shutdown::Both);
            until(|| lock(&QUEUE).items.iter().any(|item| matches!(item, Arrived::Ended(ended) if *ended == run)));
        }

        fn restart(&mut self) {
            self.quit();
            (self.stream, self.events) = connect();
        }

        fn command(&mut self) -> String {
            let mut length = [0; 4];
            self.stream.read_exact(&mut length).unwrap();
            let mut text = vec![0; u32::from_le_bytes(length) as usize];
            self.stream.read_exact(&mut text).unwrap();
            String::from_utf8(text).unwrap()
        }

        fn commands<const N: usize>(&mut self) -> [String; N] {
            std::array::from_fn(|_| self.command())
        }

        fn write(&mut self, kind: u8, body: &[u8]) {
            let head = (body.len() as u32).to_le_bytes();
            self.stream.write_all(&[&head, [kind].as_slice(), body].concat()).unwrap();
        }

        fn take(&self) -> Vec<Event> {
            loom_webkit_receive();
            self.events.try_iter().filter(|event| event.kind != Kind::Waiting).collect()
        }

        fn hear(&mut self, page: u32, name: &str, rest: &str) -> Vec<Event> {
            self.write(TEXT, format!("{{\"event\":\"{name}\",\"page\":{page}{rest}}}").as_bytes());
            until(has_arrived);
            self.take()
        }

        fn paint(&mut self, page: u32, shade: u8) {
            let head: Vec<u8> = [page, 2, 1, 0, 0, 2, 1].iter().flat_map(|part: &u32| part.to_le_bytes()).collect();
            self.write(PIXELS, &[head.as_slice(), &[shade; 8]].concat());
        }

        fn open_after(&mut self, command: String) -> u32 {
            assert_eq!(self.command(), command);
            self.open()
        }

        fn open(&mut self) -> u32 {
            let page = loom_webkit_open(c"{\"store\":\"private\"}".into());
            assert_eq!(self.command(), format!("{{\"do\":\"open\",\"page\":{page},\"store\":\"private\"}}"));
            page
        }
    }

    fn send(page: u32, action: &str, ticket: u32, values: &str) -> bool {
        let [action, values] = [action, values].map(|text| char_p::Box::try_from(text.to_owned()).unwrap());
        loom_webkit_send(page, action.as_ref(), ticket, values.as_ref())
    }

    fn asks(page: u32, action: &str, rest: &str) -> String {
        format!("{{\"do\":\"{action}\",\"page\":{page}{rest}}}")
    }

    fn kinds(events: &[Event]) -> Vec<Kind> {
        events.iter().map(|event| event.kind).collect()
    }

    fn mouse(page: u32, kind: LoomWebkitInputKind, button: u32) {
        assert!(loom_webkit_input(page, LoomWebkitInput { kind, x: 1.5, y: 2., dx: 0., dy: 0., button, clicks: 1, modifiers: 17 }));
    }

    fn pointer(page: u32, kind: u32, button: u32, held: bool) -> String {
        asks(page, "pointer", &format!(",\"kind\":{kind},\"x\":1.5,\"y\":2,\"clicks\":1,\"modifiers\":1,\"button\":{button},\"held\":{held}"))
    }

    #[test]
    fn a_run_that_ends_takes_only_its_own_pages() {
        let mut helper = Helper::new();
        let old = helper.open();
        loom_webkit_focus(old, true, 0);
        helper.restart();
        let new = helper.open();
        let events = helper.hear(new, "paste", ",\"question\":12");
        assert_eq!(events.iter().map(|event| (event.kind, event.page)).collect::<Vec<_>>(), [(Kind::Ended, old), (Kind::Paste, new)]);
        assert_eq!((FOCUS.get(), HELD.get()), (None, Some(new)));
        assert!(!send(old, "reload", 0, "{}"));
        arrive(Arrived::Ended(LAST_RUN.load(Ordering::Relaxed) - 1));
        assert_eq!(kinds(&helper.take()), []);
        assert!(send(new, "stop", 0, "{}"));
        assert_eq!(helper.command(), asks(new, "stop", ""));
    }

    #[test]
    fn a_size_is_refused_only_by_a_page_that_ended_and_the_next_page_takes_it() {
        let mut helper = Helper::new();
        let size = "{\"width\":100,\"height\":80,\"scale\":1,\"dark\":false}";
        let taken = |page| asks(page, "size", ",\"width\":100,\"height\":80,\"scale\":1,\"dark\":false");
        let old = helper.open();
        assert!(send(old, "size", 0, size));
        assert_eq!(helper.command(), taken(old));
        helper.quit();
        assert!(!send(old, "size", 0, size));
        assert_eq!(kinds(&helper.take()), [Kind::Ended]);
        helper.restart();
        assert!(!send(old, "size", 0, size));
        let new = helper.open();
        assert!(send(new, "size", 0, size));
        assert_eq!(helper.command(), taken(new));
    }

    #[test]
    fn what_an_earlier_run_sent_is_dropped() {
        let mut helper = Helper::new();
        let page = helper.open();
        helper.write(TEXT, asks(page, "", "").replace("\"do\":\"\"", "\"event\":\"started\"").as_bytes());
        until(has_arrived);
        let run = LAST_RUN.load(Ordering::Relaxed);
        helper.quit();
        assert_eq!(kinds(&helper.take()), [Kind::Ended]);
        arrive(Arrived::Text(run - 1, format!("{{\"event\":\"started\",\"page\":{page}}}")));
        assert_eq!(kinds(&helper.take()), []);
    }

    #[test]
    fn overlapping_starts_launch_one_helper_at_a_time() {
        for (first, launches) in [(Some(true), 1), (Some(false), 2), (None, 2)] {
            let alone = lock(&ALONE);
            let (entered, is_entered) = channel();
            let (release, is_released) = channel::<()>();
            let install = || *lock(&RUN) = Some(Run { number: 0, commands: channel().0, sheets: HashMap::new() });
            let one = thread::spawn(move || {
                start(|| {
                    entered.send(()).unwrap();
                    is_released.recv().unwrap();
                    if first == Some(true) {
                        install();
                    }
                    if first == Some(false) { Err(io::ErrorKind::NotFound.into()) } else { Ok(()) }
                })
            });
            is_entered.recv_timeout(SOON).unwrap();
            let (launched, count) = channel();
            let two = thread::spawn(move || {
                start(|| {
                    launched.send(()).unwrap();
                    install();
                    Ok(())
                })
            });
            assert!(count.recv_timeout(Duration::from_millis(50)).is_err());
            release.send(()).unwrap();
            assert_eq!((one.join().unwrap(), two.join().unwrap()), (first == Some(true), true));
            assert_eq!(1 + count.try_iter().count(), launches);
            lock(&RUN).take();
            drop(alone);
        }
    }

    #[test]
    fn a_page_opens_only_with_a_helper_and_whole_options() {
        let mut helper = Helper::new();
        assert_eq!(loom_webkit_open(c"[]".into()), 0);
        let page = helper.open();
        assert_ne!(page, 0);
        helper.quit();
        assert_eq!(loom_webkit_open(c"{}".into()), 0);
        assert_eq!(PAGES.with_borrow(BTreeMap::len), 1);
    }

    #[test]
    fn a_load_that_fails_ends_the_page_unless_it_loads_again() {
        let mut helper = Helper::new();
        let page = helper.open();
        assert!(!send(page, "load", 0, "[]"));
        helper.quit();
        helper.take();
        assert!(!send(page, "load", 0, "{\"url\":\"a\"}"));
        assert_eq!(kinds(&helper.take()), [Kind::Abandoned]);

        helper.restart();
        let page = helper.open();
        with(page, |page| page.run = 0);
        assert!(!send(page, "load", 0, "{\"url\":\"a\"}"));
        with(page, |page| page.run = LAST_RUN.load(Ordering::Relaxed));
        assert!(send(page, "load", 0, "{\"url\":\"b\"}"));
        assert_eq!(helper.command(), asks(page, "load", ",\"url\":\"b\""));
        assert_eq!(kinds(&helper.take()), []);
        with(page, |page| page.run = 0);
        assert!(!send(page, "load", 0, "{\"url\":\"c\"}"));
        assert_eq!(kinds(&helper.take()), [Kind::Ended, Kind::Abandoned]);
    }

    #[test]
    fn only_the_open_menu_chooses_and_only_once() {
        let mut helper = Helper::new();
        let page = helper.open();
        let mut offer = |helper: &mut Helper, count: usize| {
            let entries = vec!["{\"title\":\"One\"}"; count].join(",");
            helper.hear(page, "options", &format!(",\"entries\":[{entries}]")).remove(0).ticket
        };
        let first = offer(&mut helper, 2);
        let second = offer(&mut helper, 1);
        assert!(!send(page, "answer", first, "{\"index\":0,\"text\":\"\"}"));
        assert_eq!(HELD.get(), Some(page));
        assert!(send(page, "answer", second, "{\"index\":0,\"text\":\"a\\\"b\"}"));
        assert!(!send(page, "answer", second, "{}"));
        assert_eq!((helper.command(), HELD.get()), (asks(page, "choose", ",\"index\":0,\"text\":\"a\\\"b\""), None));
        for values in ["{\"index\":5,\"text\":\"\"}", "{\"index\":-1}", "{}"] {
            let menu = offer(&mut helper, 2);
            assert!(send(page, "answer", menu, values));
            assert_eq!(helper.command(), asks(page, "choose", ""));
        }
        offer(&mut helper, 1);
        assert_eq!(helper.hear(page, "options", ",\"entries\":[]")[0].options, []);
        assert_eq!(HELD.get(), None);
        let menu = offer(&mut helper, 1);
        assert_eq!(kinds(&helper.hear(page, "crashed", "")), [Kind::Ended]);
        assert!(!send(page, "answer", menu, "{\"index\":0}"));
        assert_eq!(HELD.get(), None);
    }

    #[test]
    fn a_page_reads_the_clipboard_once_and_only_after_a_yes() {
        let mut helper = Helper::new();
        let page = helper.open();
        let mut paste = |helper: &mut Helper, question: u32| helper.hear(page, "paste", &format!(",\"question\":{question}")).remove(0).ticket;
        let denied = |question: u32| asks(page, "answer", &format!(",\"question\":{question},\"value\":false"));
        for (question, values) in [(1, "{\"index\":1,\"text\":\"\"}"), (2, "{\"index\":-1,\"text\":\"\"}"), (3, "{}")] {
            let menu = paste(&mut helper, question);
            assert!(send(page, "answer", menu, values));
            assert!(!send(page, "answer", menu, "{\"index\":0,\"text\":\"example\"}"));
            assert_eq!(helper.command(), denied(question));
        }
        let menu = paste(&mut helper, 4);
        assert!(send(page, "answer", menu, "{\"index\":0,\"text\":\"example\"}"));
        assert_eq!(helper.command(), asks(page, "answer", ",\"question\":4,\"value\":\"example\""));

        let old = paste(&mut helper, 11);
        paste(&mut helper, 12);
        assert_eq!((helper.command(), HELD.get()), (denied(11), Some(page)));
        assert!(!send(page, "answer", old, "{\"index\":0,\"text\":\"\"}"));
        helper.hear(page, "options", ",\"entries\":[]");
        assert_eq!(helper.command(), denied(12));
        paste(&mut helper, 13);
        assert!(send(page, "reload", 0, "{}"));
        assert_eq!(helper.commands(), [denied(13), asks(page, "reload", "")]);
        helper.hear(page, "started", "");
        paste(&mut helper, 14);
        helper.hear(page, "crashed", "");
        assert_eq!((helper.command(), HELD.get()), (denied(14), None));
        helper.hear(page, "started", "");
        paste(&mut helper, 15);
        loom_webkit_close(page);
        assert_eq!((helper.commands(), HELD.get()), ([denied(15), asks(page, "close", "")], None));
        loom_webkit_close(page);
        assert!(!send(page, "stop", 0, "{}"));
    }

    #[test]
    fn a_question_is_answered_once_and_not_after_a_restart() {
        let mut helper = Helper::new();
        let page = helper.open();
        let first = helper.hear(page, "decide", ",\"question\":0,\"url\":\"a\"").remove(0);
        assert_eq!((first.kind, first.text.as_deref()), (Kind::Decide, Some("a")));
        assert!(send(page, "answer", first.ticket, "{\"value\":true}"));
        assert!(!send(page, "answer", first.ticket, "{\"value\":true}"));
        assert_eq!(helper.command(), asks(page, "answer", ",\"question\":0,\"value\":true"));
        let old = helper.hear(page, "confirm", ",\"question\":1,\"text\":\"Sure?\"").remove(0);
        helper.restart();
        let next = helper.open();
        assert!(!send(page, "answer", old.ticket, "{\"value\":true}"));
        assert!(!send(next, "answer", old.ticket, "{\"value\":true}"));
    }

    #[test]
    fn a_held_button_ends_with_its_release_focus_picture_or_page() {
        use LoomWebkitInputKind::*;
        let mut helper = Helper::new();
        let page = helper.open();
        mouse(page, Press, 0);
        mouse(page, Move, 0);
        mouse(page, Release, 0);
        mouse(page, Move, 0);
        assert_eq!(helper.commands(), [pointer(page, 1, 1, true), pointer(page, 0, 1, true), pointer(page, 2, 1, true), pointer(page, 0, 1, false)]);
        mouse(page, Press, 1);
        loom_webkit_focus(page, false, 0);
        mouse(page, Move, 0);
        assert_eq!(helper.commands(), [pointer(page, 1, 3, true), asks(page, "focus", ",\"value\":false"), pointer(page, 0, 1, false)]);
        mouse(page, Press, 2);
        assert!(send(page, "hide", 0, "{}"));
        mouse(page, Move, 0);
        assert_eq!(helper.commands(), [pointer(page, 1, 2, true), asks(page, "hide", ""), pointer(page, 0, 1, false)]);
        mouse(page, Press, 9);
        helper.hear(page, "crashed", "");
        mouse(page, Move, 0);
        assert_eq!(helper.commands(), [pointer(page, 1, 1, true), pointer(page, 0, 1, false)]);
        let wheel = LoomWebkitInput { kind: Wheel, x: 3., y: 4., dx: 40., dy: -20., button: 0, clicks: 0, modifiers: 18 };
        assert!(loom_webkit_input(page, wheel));
        assert_eq!(helper.command(), asks(page, "wheel", ",\"x\":3,\"y\":4,\"dx\":-1,\"dy\":0.5,\"modifiers\":2"));
        assert!(!loom_webkit_input(page, LoomWebkitInput { x: f64::NAN, ..wheel }));
    }

    #[test]
    fn a_crashed_page_is_silent_until_it_loads_again() {
        let mut helper = Helper::new();
        let page = helper.open();
        assert_eq!(kinds(&helper.hear(page, "crashed", "")), [Kind::Ended]);
        assert_eq!(kinds(&helper.hear(page, "finished", "")), []);
        assert_eq!(kinds(&helper.hear(page, "crashed", "")), []);
        for action in ["run", "call", "find"] {
            assert!(!send(page, action, 1, "{}"));
        }
        assert!(send(page, "reload", 0, "{}"));
        assert!(send(page, "find", 7, "{\"text\":\"a\"}"));
        assert_eq!(helper.commands(), [asks(page, "reload", ""), asks(page, "find", ",\"call\":7,\"text\":\"a\"")]);
        assert_eq!(kinds(&helper.hear(page, "started", "")), [Kind::Started]);
        assert_eq!(kinds(&helper.hear(page, "finished", "")), [Kind::Finished]);
        assert_eq!(kinds(&helper.hear(page, "crashed", "")), [Kind::Ended]);
        assert_eq!(kinds(&helper.hear(page, "started", "")), [Kind::Started]);
        assert_eq!(kinds(&helper.hear(page, "crashed", "")), [Kind::Ended]);
        helper.hear(page, "started", "");
        loom_webkit_close(page);
        assert_eq!(kinds(&helper.hear(page, "crashed", "")), []);
    }

    #[test]
    fn progress_of_the_page_before_is_dropped() {
        let mut helper = Helper::new();
        let page = helper.open();
        helper.hear(page, "started", "");
        assert_eq!(helper.hear(page, "progress", ",\"value\":0.4")[0].value, 0.4);
        assert!(send(page, "reload", 0, "{}"));
        assert_eq!(kinds(&helper.hear(page, "progress", ",\"value\":0.9")), []);
        helper.hear(page, "started", "");
        assert_eq!(helper.hear(page, "progress", ",\"value\":0.2")[0].value, 0.2);
    }

    #[test]
    fn a_frame_is_shown_once_also_while_the_page_is_hidden_or_has_a_menu() {
        let mut helper = Helper::new();
        let page = helper.open();
        helper.paint(page, 7);
        until(has_arrived);
        assert_eq!(helper.events.recv_timeout(SOON), Ok(Event::default()));
        let picture = helper.take().remove(0);
        assert_eq!((picture.kind, picture.page), (Kind::Picture, page));
        assert_eq!((loom_image_width(picture.code), loom_image_height(picture.code)), (2, 1));
        loom_webkit_receive();
        assert!(send(page, "hide", 0, "{}"));
        helper.hear(page, "options", ",\"entries\":[{\"title\":\"One\"}]");
        assert_eq!(helper.commands(), [asks(page, "shown", ""), asks(page, "hide", "")]);
        helper.paint(page, 8);
        until(has_arrived);
        assert_eq!(kinds(&helper.take()), []);
        assert!(send(page, "stop", 0, "{}"));
        assert_eq!(helper.commands(), [asks(page, "shown", ""), asks(page, "stop", "")]);
        loom_webkit_close(page);
        assert_eq!(loom_image_width(picture.code), 0);
    }

    #[test]
    fn a_frame_on_its_way_ends_with_its_page_and_its_run() {
        let mut helper = Helper::new();
        let page = helper.open();
        helper.paint(page, 7);
        until(has_arrived);
        loom_webkit_close(page);
        assert_eq!(kinds(&helper.take()), []);
        let page = helper.open_after(asks(page, "close", ""));
        helper.paint(page, 7);
        until(has_arrived);
        let earlier = LAST_RUN.load(Ordering::Relaxed);
        helper.restart();
        let next = helper.open();
        let head: Vec<u8> = [next, 2, 1, 0, 0, 2, 1].iter().flat_map(|part: &u32| part.to_le_bytes()).collect();
        assert!(!paint(earlier, &[head.as_slice(), &[1; 8]].concat()));
        helper.paint(page, 9);
        helper.paint(next, 9);
        until(has_arrived);
        let events = helper.take();
        assert_eq!(events.iter().map(|event| (event.kind, event.page)).collect::<Vec<_>>(), [(Kind::Picture, next), (Kind::Ended, page)]);
        assert_eq!(helper.command(), asks(next, "shown", ""));
    }

    #[test]
    fn a_frame_wakes_only_the_window_loop() {
        let mut helper = Helper::new();
        let page = helper.open();
        let (send, mut frames) = unbounded();
        *lock(&FRAMES) = Some(send);
        helper.paint(page, 7);
        until(|| frames.try_recv().is_ok());
        lock(&FRAMES).take();
        assert!(helper.events.try_recv().is_err());
        assert!(draw());
        assert!(!draw());
        assert_eq!(helper.command(), asks(page, "shown", ""));
    }

    #[test]
    fn a_key_goes_to_the_app_and_never_to_the_page_by_itself() {
        let mut helper = Helper::new();
        let page = helper.open();
        let press = |text: &'static str, down| typed(&Keystroke::parse(text).unwrap(), down, false, || Some("pasted".into()));
        let told = |helper: &Helper| helper.events.try_iter().map(|event| (event.kind, event.detail.unwrap(), event.text.unwrap(), event.code)).collect::<Vec<_>>();
        assert!(!press("escape", true));
        loom_webkit_focus(page, true, -1);
        let tab = |down| asks(page, "key", &format!(",\"key\":\"tab\",\"text\":\"\",\"modifiers\":1,\"down\":{down}"));
        assert_eq!(helper.commands(), [asks(page, "focus", ",\"value\":true"), tab(true), tab(false)]);
        assert!(press("escape", true) && press("ctrl-f", true) && press("ctrl-v", true) && press("ctrl-v", false));
        let key = |name: &str, text: &str, code| (Kind::Key, name.to_owned(), text.to_owned(), code);
        assert_eq!(told(&helper), [key("escape", "", 16), key("f", "", 18), key("v", "pasted", 18), key("v", "", 2)]);
        assert!(send(page, "stop", 0, "{}"));
        assert_eq!(helper.command(), asks(page, "stop", ""));

        helper.hear(page, "options", ",\"entries\":[{\"title\":\"One\"}]");
        assert!(!press("escape", true));
        helper.hear(page, "options", ",\"entries\":[]");
        with(page, |page| page.ended = true);
        assert!(press("a", true));
        with(page, |page| page.ended = false);
        assert!(press("a", true));
        assert_eq!(told(&helper).len(), 1);
        loom_webkit_focus(page, false, 0);
        assert!(!press("a", true));
    }
}
