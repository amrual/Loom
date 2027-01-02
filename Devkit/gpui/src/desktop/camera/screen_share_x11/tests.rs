use super::super::loom_camera_stop;
use super::*;
use std::{
    collections::BTreeMap,
    io::{Read, Write},
    sync::{Arc, MutexGuard, mpsc},
    thread,
};

const ROOT: u32 = 500;
const OTHER_ROOT: u32 = 600;

#[derive(Clone, Copy)]
struct Drawable {
    width: u16,
    height: u16,
    visual: u32,
    blue: u8,
    readable: bool,
}

fn drawable(width: u16, height: u16, blue: u8) -> Drawable {
    Drawable { width, height, visual: 33, blue, readable: true }
}

struct State {
    seen: Vec<Vec<u32>>,
    links: u32,
    closed: u32,
    roots: BTreeMap<u32, Drawable>,
    windows: BTreeMap<u32, Drawable>,
    monitors: Vec<(u32, i16, i16, u16, u16, bool)>,
    atoms: Vec<&'static str>,
    properties: BTreeMap<(u32, u32), (u32, u8, Vec<u8>)>,
    extensions: BTreeMap<&'static str, u8>,
    pointer: Option<(i16, i16)>,
    most_significant_first: bool,
    missing: usize,
    depth: u8,
    bits: u8,
    pad: u8,
    reject_redirect: bool,
    cuts: bool,
    during_read: Option<Box<dyn FnMut(&mut State) + Send>>,
}

#[derive(Clone)]
struct Fake(Arc<Mutex<State>>);

fn word(value: u16) -> [u8; 2] {
    value.to_le_bytes()
}

fn long(value: u32) -> [u8; 4] {
    value.to_le_bytes()
}

fn reply(detail: u8, fields: &[u8], more: &[u8]) -> Vec<u8> {
    let mut reply = vec![1, detail, 0, 0];
    reply.extend(long(more.len().div_ceil(4) as u32));
    reply.extend(fields);
    reply.resize(32, 0);
    reply.extend(more);
    reply.resize(32 + more.len().div_ceil(4) * 4, 0);
    reply
}

fn failure() -> Vec<u8> {
    let mut error = vec![0, 9];
    error.resize(32, 0);
    error
}

impl State {
    fn greeting(&self) -> Vec<u8> {
        let visual = |number: u32, masks: [u32; 3]| [&long(number)[..], &[4, 8], &word(256), masks.map(long).as_flattened(), &[0; 4]].concat();
        let mut body = [&long(1)[..], &long(0x20_0000), &long(0x1f_ffff), &long(0), &word(5), &word(65535)].concat();
        body.extend([self.roots.len() as u8, 2, self.most_significant_first.into(), 0, 32, 32, 8, 255, 0, 0, 0, 0]);
        body.extend(b"hello\0\0\0");
        body.extend([24, self.bits, self.pad, 0, 0, 0, 0, 0, 30, 32, 32, 0, 0, 0, 0, 0]);
        for (number, root) in &self.roots {
            body.extend(long(*number));
            body.extend([0; 16]);
            body.extend([word(root.width), word(root.height)].concat());
            body.extend([0; 8]);
            body.extend(long(root.visual));
            body.extend([0, 0, 24, 2, 24, 0, 2, 0, 0, 0, 0, 0]);
            body.extend(visual(33, [0xff0000, 0xff00, 0xff]));
            body.extend(visual(34, [0xff, 0xff00, 0xff0000]));
            body.extend([30, 0, 1, 0, 0, 0, 0, 0]);
            body.extend(visual(35, [0x3ff0_0000, 0xffc00, 0x3ff]));
        }
        [&[1, 0][..], &word(11), &word(0), &word((body.len() / 4) as u16), &body].concat()
    }

    fn answer(&mut self, opcode: u8, detail: u8, body: &[u8]) -> Option<Vec<u8>> {
        let number = |at: usize| u32::from_le_bytes(body[at..at + 4].try_into().unwrap());
        let half = |at: usize| u16::from_le_bytes(body[at..at + 2].try_into().unwrap());
        Some(match opcode {
            98 => {
                let name = &body[4..4 + usize::from(half(0))];
                let found = self.extensions.iter().find(|(known, _)| known.as_bytes() == name).map(|(_, opcode)| *opcode);
                reply(0, &[found.is_some().into(), found.unwrap_or(0)], &[])
            }
            43 => reply(0, &[], &[]),
            140 if detail == 0 => reply(0, [long(1), long(6)].as_flattened(), &[]),
            140 => {
                let list: Vec<u8> = self
                    .monitors
                    .iter()
                    .flat_map(|&(atom, x, y, width, height, primary)| {
                        let area = [word(x as u16), word(y as u16), word(width), word(height)].concat();
                        [&long(atom)[..], &[primary.into(), 0, 0, 0], &area, &[0; 8]].concat()
                    })
                    .collect();
                reply(0, [long(0), long(self.monitors.len() as u32)].as_flattened(), &list)
            }
            142 if detail == 0 => reply(0, [long(0), long(4)].as_flattened(), &[]),
            142 => return self.reject_redirect.then(failure),
            17 => {
                let name = self.atoms.get(number(0) as usize - 100).copied().unwrap_or("DP");
                reply(0, &word(name.len() as u16), name.as_bytes())
            }
            16 => {
                let name = &body[4..4 + usize::from(half(0))];
                let atom = self.atoms.iter().position(|known| known.as_bytes() == name).map_or(0, |index| 100 + index as u32);
                reply(0, &long(atom), &[])
            }
            20 => match self.properties.get(&(number(0), number(4))) {
                Some((kind, format, value)) => {
                    let count = value.len() / usize::from(*format / 8);
                    reply(*format, [long(*kind), long(0), long(count as u32)].as_flattened(), value)
                }
                None => reply(0, &[], &[]),
            },
            38 => {
                let (x, y) = self.pointer.unwrap_or_default();
                reply(self.pointer.is_some().into(), &[&[0; 12][..], &word(x as u16), &word(y as u16)].concat(), &[])
            }
            138 if detail == 0 => reply(0, &long(4), &[]),
            138 => {
                let shape = [word(2), word(1), word(1), word(0)].concat();
                reply(0, &[&long(0)[..], &shape].concat(), &[1, 2, 3, 255, 4, 5, 6, 255])
            }
            14 => match self.windows.get(&number(0)) {
                Some(window) => reply(24, &[&long(ROOT)[..], &[0; 4], &word(window.width), &word(window.height)].concat(), &[]),
                None => failure(),
            },
            73 => {
                let (x, y, width, height) = (half(4), half(6), half(8), half(10));
                let found = self.roots.get(&number(0)).or_else(|| self.windows.get(&number(0))).copied();
                let Some(found) = found.filter(|found| found.readable && x + width <= found.width && y + height <= found.height) else {
                    return Some(failure());
                };
                let mut rows: Vec<u8> = (y..y + height)
                    .flat_map(|row| (x..x + width).flat_map(move |column| if width <= 64 { [found.blue, row as u8, column as u8, 0] } else { [found.blue; 4] }))
                    .collect();
                rows.truncate(rows.len() - self.missing);
                if let Some(mut during) = self.during_read.take() {
                    during(self);
                    self.during_read.get_or_insert(during);
                }
                reply(self.depth, &long(found.visual), &rows)
            }
            _ => failure(),
        })
    }
}

impl Fake {
    fn new() -> Self {
        Self(Arc::new(Mutex::new(State {
            seen: Vec::new(),
            links: 0,
            closed: 0,
            roots: [(ROOT, drawable(8, 4, 100))].into(),
            windows: BTreeMap::new(),
            monitors: Vec::new(),
            atoms: Vec::new(),
            properties: BTreeMap::new(),
            extensions: [("RANDR", 140), ("Composite", 142), ("XFIXES", 138)].into(),
            pointer: None,
            most_significant_first: false,
            missing: 0,
            depth: 24,
            bits: 32,
            pad: 32,
            reject_redirect: false,
            cuts: false,
            during_read: None,
        })))
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap()
    }

    fn requests(&self) -> Vec<Vec<u32>> {
        std::mem::take(&mut self.state().seen)
    }

    fn pictures_asked(&self) -> Vec<Vec<u32>> {
        self.requests().into_iter().filter(|request| request[0] == 73).collect()
    }

    fn connect(&self, screen: usize) -> Option<Server> {
        let (client, server) = UnixStream::pair().unwrap();
        self.state().links += 1;
        let fake = self.clone();
        thread::spawn(move || {
            fake.serve(server);
            fake.state().closed += 1;
        });
        Server::new(client, screen, Vec::new(), Vec::new())
    }

    fn serve(&self, mut link: UnixStream) {
        let mut setup = [0; 12];
        if link.read_exact(&mut setup).is_err() || link.write_all(&self.state().greeting()).is_err() {
            return;
        }
        let mut sequence = 0u16;
        let mut head = [0; 4];
        while link.read_exact(&mut head).is_ok() {
            let mut body = vec![0; usize::from(u16::from_le_bytes([head[2], head[3]])) * 4 - 4];
            if link.read_exact(&mut body).is_err() {
                return;
            }
            sequence = sequence.wrapping_add(1);
            let (answer, cut) = {
                let mut state = self.state();
                let number = |at: usize| body.get(at..at + 4).map_or(0, |bytes| u32::from_le_bytes(bytes.try_into().unwrap()));
                let half = |at: usize| u32::from(u16::from_le_bytes([body[at], body[at + 1]]));
                let request = match head[0] {
                    14 => vec![14, number(0)],
                    73 => vec![73, number(0), half(4), half(6), half(8), half(10)],
                    142 if head[1] == 1 => vec![142, 1, number(0), body[4].into()],
                    opcode => vec![opcode.into(), head[1].into()],
                };
                if head[0] != 43 && !body.ends_with(b"BIG-REQUESTS") {
                    state.seen.push(request);
                }
                (state.answer(head[0], head[1], &body), state.cuts && head[0] == 73)
            };
            let Some(mut answer) = answer else { continue };
            answer[2..4].copy_from_slice(&sequence.to_le_bytes());
            if cut && answer[0] == 1 {
                answer.truncate(40);
                _ = link.write_all(&answer);
                return;
            }
            if link.write_all(&answer).is_err() {
                return;
            }
        }
    }
}

fn settings() -> LoomScreenShare {
    LoomScreenShare { window: 0, device: 0, width: 270, height: 180, frames_per_second: 100., cursor: false }
}

fn of_screen(number: u32) -> LoomScreenShare {
    LoomScreenShare { device: number, ..settings() }
}

fn of_window(number: u32) -> LoomScreenShare {
    LoomScreenShare { window: number.into(), ..settings() }
}

fn reader(fake: &Fake) -> Reader<impl Fn() -> Option<Server> + use<>> {
    let fake = fake.clone();
    Reader { connect: move || fake.connect(0), server: None }
}

fn picture(blue: u8, columns: std::ops::Range<u8>, rows: std::ops::Range<u8>) -> Picture {
    let bgrx = rows.clone().flat_map(|row| columns.clone().flat_map(move |column| [blue, row, column, 0])).collect();
    Picture { width: columns.len(), height: rows.len(), bgrx }
}

fn open() -> bool {
    true
}

fn until(done: impl Fn() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(10));
        thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_locked_screen_stops_reads_until_unlock() {
    let fake = Fake::new();
    fake.state().monitors = vec![(101, 0, 0, 5, 4, false)];
    let locked = Arc::new(Mutex::new(false));
    let allowed = || !*locked.lock().unwrap();
    let mut next = reader(&fake);
    assert!(next.picture(&of_screen(101), &allowed).is_some());
    assert!(!fake.requests().is_empty());
    *locked.lock().unwrap() = true;
    assert_eq!(next.picture(&of_screen(101), &allowed), None);
    assert!(fake.requests().is_empty());
    until(|| fake.state().closed == 1);
    *locked.lock().unwrap() = false;
    assert!(next.picture(&of_screen(101), &allowed).is_some());
    assert_eq!(fake.state().links, 2);
    let during = locked.clone();
    fake.state().during_read = Some(Box::new(move |_| *during.lock().unwrap() = true));
    assert_eq!(next.picture(&of_screen(101), &allowed), None);
}

#[test]
fn a_lock_between_two_strips_leaves_nothing_of_the_picture() {
    let fake = Fake::new();
    fake.state().extensions.remove("RANDR");
    fake.state().roots = [(ROOT, drawable(1600, 1000, 90))].into();
    let asked = Cell::new(0);
    let allowed = || {
        asked.set(asked.get() + 1);
        asked.get() < 4
    };
    assert_eq!(reader(&fake).picture(&settings(), &allowed), None);
    assert_eq!(asked.get(), 4);
    assert_eq!(fake.pictures_asked().len(), 1);
}

#[test]
fn a_screen_is_read_at_its_place_on_the_root() {
    let fake = Fake::new();
    fake.state().monitors = vec![(101, 0, 0, 5, 4, false), (102, 5, 1, 3, 2, false)];
    let mut next = reader(&fake);
    assert_eq!(next.picture(&of_screen(102), &open), Some(picture(100, 5..8, 1..3)));
    assert_eq!(fake.pictures_asked(), [[73, ROOT, 5, 1, 3, 2]]);
    fake.state().monitors = vec![(102, 0, 2, 8, 2, false)];
    assert_eq!(next.picture(&of_screen(102), &open), Some(picture(100, 0..8, 2..4)));
    fake.state().monitors = vec![(101, 0, 0, 5, 4, false)];
    assert_eq!(next.picture(&of_screen(102), &open), None);
    assert_eq!(reader(&fake).picture(&of_screen(0), &open), None);
    fake.state().extensions.remove("RANDR");
    assert_eq!(reader(&fake).picture(&of_screen(0), &open), Some(picture(100, 0..8, 0..4)));
    assert_eq!(fake.state().links, 3);
}

#[test]
fn each_screen_of_the_server_has_its_own_root() {
    let fake = Fake::new();
    fake.state().roots.insert(OTHER_ROOT, drawable(3, 2, 60));
    let server = fake.connect(1).unwrap();
    assert!(server.monitors().is_empty());
    fake.state().extensions.remove("RANDR");
    let mut server = Reader { connect: || fake.connect(1), server: None };
    assert_eq!(server.picture(&settings(), &open), Some(picture(60, 0..3, 0..2)));
    let whole = server.server.as_ref().unwrap().monitors();
    assert_eq!(whole.iter().map(|monitor| (monitor.number, monitor.width, monitor.height)).collect::<Vec<_>>(), [(0, 3, 2)]);
    assert!(fake.connect(2).is_none());
}

#[test]
fn a_large_screen_comes_in_several_answers_of_the_allowed_size() {
    let fake = Fake::new();
    fake.state().extensions.remove("RANDR");
    fake.state().roots = [(ROOT, drawable(1600, 1000, 90))].into();
    let shown = reader(&fake).picture(&settings(), &open).unwrap();
    assert_eq!((shown.width, shown.height), (270, 168));
    assert_eq!(shown.bgrx, vec![90; 270 * 168 * 4]);
    let read = fake.pictures_asked();
    assert_eq!(read.len(), 2);
    assert_eq!(read.iter().map(|request| request[5]).sum::<u32>(), 1000);
    assert!(read.iter().all(|request| request[4] * request[5] * 4 <= 4 << 20));
}

#[test]
fn the_pointer_is_drawn_where_its_hot_spot_is_when_asked() {
    let fake = Fake::new();
    fake.state().monitors = vec![(102, 5, 1, 3, 2, false)];
    fake.state().pointer = Some((7, 2));
    let plain = || picture(100, 5..8, 1..3);
    assert_eq!(reader(&fake).picture(&of_screen(102), &open), Some(plain()));
    assert!(!fake.requests().iter().any(|request| matches!(request[0], 38 | 138)));
    let share = LoomScreenShare { cursor: true, ..of_screen(102) };
    let mut next = reader(&fake);
    let mut pointed = plain();
    pointed.bgrx.splice(16.., [1, 2, 3, 0, 4, 5, 6, 0]);
    assert_eq!(next.picture(&share, &open), Some(pointed));
    fake.state().windows.insert(7, drawable(3, 3, 9));
    fake.state().pointer = Some((-1, 0));
    let window = LoomScreenShare { cursor: true, ..of_window(7) };
    assert_eq!(reader(&fake).picture(&window, &open), Some(picture(9, 0..3, 0..3)));
    fake.state().pointer = Some((1, 1));
    let mut own = picture(9, 0..3, 0..3);
    own.bgrx.splice(12..20, [1, 2, 3, 0, 4, 5, 6, 0]);
    assert_eq!(reader(&fake).picture(&window, &open), Some(own));
    fake.state().pointer = None;
    assert_eq!(next.picture(&share, &open), Some(plain()));
    fake.state().pointer = Some((7, 2));
    fake.state().extensions.remove("XFIXES");
    assert_eq!(reader(&fake).picture(&share, &open), Some(plain()));
}

#[test]
fn a_window_is_kept_whole_from_the_first_picture_on() {
    let fake = Fake::new();
    fake.state().windows.insert(7, drawable(3, 2, 9));
    let mut next = reader(&fake);
    assert_eq!(fake.state().links, 0);
    assert_eq!(next.picture(&of_window(7), &open), Some(picture(9, 0..3, 0..2)));
    let read = |width| vec![vec![14, 7], vec![73, 7, 0, 0, width, 2], vec![14, 7]];
    let redirect = [vec![142, 0], vec![142, 1, 7, 0]];
    assert_eq!(fake.requests(), [&[vec![98, 0]][..], &redirect, &read(3)].concat());
    fake.state().windows.get_mut(&7).unwrap().width = 2;
    assert_eq!(next.picture(&of_window(7), &open), Some(picture(9, 0..2, 0..2)));
    assert_eq!(fake.requests(), read(2));
    fake.state().windows.remove(&7);
    assert_eq!(next.picture(&of_window(7), &open), None);
    assert_eq!(fake.requests(), [vec![14, 7]]);
    fake.state().windows.insert(7, drawable(1, 1, 8));
    assert_eq!(next.picture(&of_window(7), &open), Some(picture(8, 0..1, 0..1)));
    assert_eq!(fake.requests().iter().map(|request| request[0]).collect::<Vec<_>>(), [142, 142, 14, 73, 14]);
    assert_eq!(fake.state().links, 1);
}

#[test]
fn unsupported_formats_and_failed_redirection_give_no_image() {
    let fake = Fake::new();
    fake.state().windows.insert(7, drawable(3, 2, 0));
    let shown = || reader(&fake).picture(&of_window(7), &open);
    fake.state().reject_redirect = true;
    assert_eq!(shown(), None);
    assert!(fake.pictures_asked().is_empty());
    fake.state().reject_redirect = false;
    for depth in [16, 30] {
        fake.state().depth = depth;
        assert_eq!(shown(), None);
    }
    fake.state().depth = 24;
    fake.state().bits = 24;
    assert_eq!(shown(), None);
    fake.state().bits = 32;
    fake.state().pad = 64;
    assert_eq!(shown(), None);
    fake.state().pad = 32;
    assert!(shown().is_some());
}

#[test]
fn a_window_that_grows_or_closes_during_the_read_gives_no_image() {
    let fake = Fake::new();
    fake.state().windows.insert(7, drawable(3, 2, 0));
    let mut next = reader(&fake);
    fake.state().during_read = Some(Box::new(|state| state.windows.get_mut(&7).unwrap().width = 4));
    assert_eq!(next.picture(&of_window(7), &open), None);
    fake.state().during_read = Some(Box::new(|state| _ = state.windows.remove(&7)));
    assert_eq!(next.picture(&of_window(7), &open), None);
}

#[test]
fn a_picture_that_cannot_be_read_is_left_out() {
    let fake = Fake::new();
    let whole = drawable(3, 2, 9);
    fake.state().windows.insert(7, whole);
    let mut next = reader(&fake);
    let changes: [fn(&mut State); 5] = [
        |state| state.windows.get_mut(&7).unwrap().readable = false,
        |state| state.windows.get_mut(&7).unwrap().visual = 34,
        |state| state.windows.get_mut(&7).unwrap().visual = 35,
        |state| state.windows.get_mut(&7).unwrap().visual = 0,
        |state| state.missing = 4,
    ];
    for change in changes {
        change(&mut fake.state());
        assert_eq!(next.picture(&of_window(7), &open), None);
        fake.state().windows.insert(7, whole);
        fake.state().missing = 0;
        assert_eq!(next.picture(&of_window(7), &open), Some(picture(9, 0..3, 0..2)));
    }
    assert_eq!(fake.state().links, 1);
    fake.state().extensions.remove("Composite");
    assert_eq!(reader(&fake).picture(&of_window(7), &open), None);
    fake.state().extensions.insert("Composite", 142);
    fake.state().most_significant_first = true;
    assert_eq!(reader(&fake).picture(&of_window(7), &open), None);
}

#[test]
fn a_broken_connection_is_opened_again() {
    let fake = Fake::new();
    fake.state().windows.insert(7, drawable(3, 2, 9));
    fake.state().cuts = true;
    let mut next = reader(&fake);
    assert_eq!(next.picture(&of_window(7), &open), None);
    fake.state().cuts = false;
    assert_eq!(next.picture(&of_window(7), &open), Some(picture(9, 0..3, 0..2)));
    assert_eq!(fake.state().links, 2);
}

type Shown = (u32, u32, u32, usize);

static SHOWN: Mutex<Vec<Shown>> = Mutex::new(Vec::new());

extern "C" fn frame(id: u32, frame: LoomCameraFrame, planes: c_slice::Raw<u8>) {
    SHOWN.lock().unwrap().push((id, frame.width, frame.height, planes.len));
}

extern "C" fn finish(_: u32, _: u32) {
    panic!("a preview does not fail");
}

fn run(id: u32, fake: &Fake, share: LoomScreenShare) -> mpsc::Receiver<()> {
    let stream = Camera { id, node: 0, frame, finish, epoch: Instant::now() };
    let fake = fake.clone();
    let (ended, end) = mpsc::channel();
    assert!(stream.start(move || {
        share.follow(stream, || {
            assert_ne!(thread::current().name(), Some("main"));
            fake.connect(0)
        }, || false);
        ended.send(()).unwrap();
        0
    }));
    end
}

fn shown(id: u32) -> usize {
    SHOWN.lock().unwrap().iter().filter(|frame| frame.0 == id).count()
}

#[test]
fn a_preview_shows_every_new_picture_until_it_is_cancelled_and_closes_its_connection() {
    let fake = Fake::new();
    fake.state().windows.insert(7, drawable(540, 540, 9));
    let end = run(71, &fake, of_window(7));
    until(|| shown(71) == 1);
    thread::sleep(Duration::from_millis(100));
    assert_eq!(shown(71), 1);
    fake.state().windows.get_mut(&7).unwrap().blue = 200;
    until(|| shown(71) == 2);
    loom_camera_stop(71);
    end.recv_timeout(Duration::from_secs(10)).unwrap();
    until(|| fake.state().closed == 1);
    assert_eq!(fake.state().links, 1);
    let frames = SHOWN.lock().unwrap().iter().filter(|frame| frame.0 == 71).map(|frame| (frame.1, frame.2, frame.3)).collect::<Vec<_>>();
    assert_eq!(frames, [(180, 180, 48600); 2]);
}

#[test]
fn closing_the_picker_during_a_read_stops_before_the_next_strip() {
    let fake = Fake::new();
    fake.state().extensions.remove("RANDR");
    fake.state().roots = [(ROOT, drawable(1600, 1000, 0))].into();
    fake.state().during_read = Some(Box::new(|_| loom_camera_stop(72)));
    let end = run(72, &fake, settings());
    end.recv_timeout(Duration::from_secs(10)).unwrap();
    until(|| fake.state().closed == 1);
    assert_eq!(fake.pictures_asked().len(), 1);
    assert_eq!(shown(72), 0);
}

#[test]
fn a_cancelled_preview_does_not_wait_for_its_next_picture() {
    let fake = Fake::new();
    fake.state().extensions.remove("RANDR");
    let end = run(73, &fake, LoomScreenShare { frames_per_second: 0.001, ..settings() });
    until(|| shown(73) == 1);
    loom_camera_stop(73);
    end.recv_timeout(Duration::from_secs(10)).unwrap();
}

#[test]
fn pictures_fit_into_the_asked_size_and_never_grow() {
    let size = |width, height| fitted(width, height, (270, 180));
    assert_eq!(size(1920, 1080), (270, 151));
    assert_eq!(size(800, 600), (240, 180));
    assert_eq!(size(270, 180), (270, 180));
    assert_eq!(size(100, 50), (100, 50));
    assert_eq!(size(100, 360), (50, 180));
    assert_eq!(size(5000, 10), (270, 1));
    assert_eq!(size(10, 5000), (1, 180));
}

#[test]
fn a_picture_is_read_in_parts_that_fit_into_one_answer() {
    let scaled = |width: usize, height: usize, asked: (usize, usize), most: usize, pixels: Option<&[u8]>| {
        let mut parts = Vec::new();
        let picture = Picture::scaled(width, height, asked, most * width * 4 + 3, |top, count| {
            parts.push(top..top + count);
            Some(pixels.map_or_else(|| vec![7; width * count * 4], |pixels| pixels[top * width * 4..(top + count) * width * 4].to_vec()))
        });
        (picture, parts)
    };
    let pixels: Vec<u8> = (0..4 * 12 * 4).map(|index: usize| (index * 37) as u8).collect();
    let whole = || Some(Picture { width: 2, height: 6, bgrx: averaged(&pixels, (4, 12), (2, 6)) });
    assert_eq!(scaled(4, 12, (2, 6), 12, Some(&pixels)), (whole(), std::iter::once(0..12).collect()));
    assert_eq!(scaled(4, 12, (2, 6), 5, Some(&pixels)), (whole(), vec![0..4, 4..8, 8..12]));
    assert_eq!(scaled(4, 12, (9, 20), 5, Some(&pixels)).0, Some(Picture { width: 4, height: 12, bgrx: pixels.clone() }));
    assert_eq!(scaled(4, 12, (1, 3), 3, None), (Some(Picture { width: 1, height: 3, bgrx: vec![7; 12] }), vec![0..3, 4..7, 8..11]));
    for empty in [scaled(0, 12, (2, 6), 5, None), scaled(4, 0, (2, 6), 5, None), scaled(4, 12, (0, 6), 5, None)] {
        assert_eq!(empty.0, None);
    }
    assert_eq!(Picture::scaled(4, 2, (2, 2), 1 << 22, |_, _| None), None);
    assert_eq!(Picture::scaled(4, 2, (2, 2), 1 << 22, |_, count| Some(vec![0; count * 4 * 3])), None);
}

#[test]
fn averages_and_planes_round_as_the_frames_of_the_application_do() {
    assert_eq!(averaged(&[1, 2, 3, 0, 2, 2, 4, 0], (2, 1), (1, 1)), [2, 2, 4, 0]);
    let planes = |bgrx: [u8; 4]| Picture { width: 1, height: 1, bgrx: bgrx.to_vec() }.planes();
    assert_eq!(planes([255, 255, 255, 0]), [235, 128, 128]);
    assert_eq!(planes([0, 0, 0, 0]), [16, 128, 128]);
    assert_eq!(planes([0, 0, 255, 0]), [63, 102, 240]);
    assert_eq!(planes([255, 0, 0, 0]), [32, 240, 118]);
    assert_eq!(Picture { width: 3, height: 3, bgrx: vec![255; 36] }.planes().len(), 9 + 4 + 4);
}

#[test]
fn the_pointer_is_mixed_into_the_rows_that_it_covers() {
    let gray = [100u8; 24];
    let (solid, clear, half) = ([1, 2, 3, 255], [0; 4], [100, 50, 0, 128]);
    let pixels = [solid, clear, half, solid].concat();
    let drawn = |left, top, first| {
        let mut rows = gray.to_vec();
        Pointer { left, top, width: 2, height: 2, bgra: pixels.clone() }.draw(&mut rows, first, 3);
        rows.chunks(4).map(<[u8]>::to_vec).collect::<Vec<_>>()
    };
    let (old, new, mixed): ([u8; 4], [u8; 4], [u8; 4]) = ([100; 4], [1, 2, 3, 100], [150, 100, 50, 100]);
    assert_eq!(drawn(1, 0, 0), [old, new, old, old, mixed, new]);
    assert_eq!(drawn(1, 7, 7), [old, new, old, old, mixed, new]);
    assert_eq!(drawn(2, 1, 0), [old, old, old, old, old, new]);
    assert_eq!(drawn(-1, -1, 0), [new, old, old, old, old, old]);
    assert_eq!(drawn(0, 6, 7), [mixed, new, old, old, old, old]);
    for (left, top) in [(3, 0), (-2, 0), (0, 2), (0, -2)] {
        assert_eq!(drawn(left, top, 0), [old; 6]);
    }
    let mut rows = gray.to_vec();
    Pointer { left: 0, top: 0, width: 2, height: 2, bgra: solid.to_vec() }.draw(&mut rows, 0, 3);
    assert_eq!(rows, gray);
    rows.truncate(13);
    Pointer { left: 1, top: 1, width: 1, height: 1, bgra: solid.to_vec() }.draw(&mut rows, 0, 3);
    assert_eq!(rows, gray[..13]);
}

#[test]
fn only_a_local_x11_session_is_read() {
    let display = |name| Display::local(None, None, Some(name));
    assert_eq!(display(":0"), Some(Display { number: 0, screen: 0 }));
    assert_eq!(display("unix:12.1"), Some(Display { number: 12, screen: 1 }));
    assert_eq!(display(":3.x"), Some(Display { number: 3, screen: 0 }));
    for other in ["", "0", ":", ":x", ":-1", "host:0", "localhost:10.0", "tcp/unix:0"] {
        assert_eq!(display(other), None, "{other}");
    }
    assert_eq!(Display::local(None, None, None), None);
    let local = |wayland, session, display| Display::local(wayland, session, display).is_some();
    assert!(!local(Some("wayland-0"), Some("wayland"), Some(":0")));
    assert!(!local(Some("wayland-0"), None, Some("")));
    assert!(local(Some("wayland-0"), Some("x11"), Some(":0")));
    assert!(local(Some("wayland-0"), None, Some(":0")));
    assert!(local(Some(""), Some("wayland"), Some(":0")));
    assert!(local(None, Some("wayland"), Some(":0")));
}

#[test]
fn only_windows_of_the_taskbar_that_the_engine_can_take_are_listed() {
    let listed = |change: fn(&mut Window)| {
        let mut window = Window { number: 7, shown: true, name: "Name".into(), width: 800, height: 600, ..Default::default() };
        change(&mut window);
        window.source(4)
    };
    let source = |title: &str| Some(Source { number: 7, width: 800, height: 600, title: title.into() });
    assert_eq!(listed(|_| {}), source("Name"));
    assert_eq!(listed(|window| window.process = Some(5)), source("Name"));
    let hidden: [fn(&mut Window); 9] = [
        |window| window.number = 0,
        |window| window.shown = false,
        |window| window.process = Some(4),
        |window| window.width = 0,
        |window| window.height = 0,
        |window| window.skips_taskbar = true,
        |window| window.normal = Some(false),
        |window| window.name = String::new(),
        |window| (window.name, window.full_name) = (String::new(), "Notes".into()),
    ];
    for change in hidden {
        assert_eq!(listed(change), None);
    }
    assert_eq!(listed(|window| window.instance = "gnome-panel".into()), None);
    assert_eq!(listed(|window| window.instance = "desktop_window".into()), None);
    assert_eq!(listed(|window| (window.instance, window.normal) = ("gnome-panel".into(), Some(true))), source("Name"));
    assert_eq!(listed(|window| window.full_name = "Заметки".into()), source("Заметки"));
}

#[test]
fn windows_with_whitespace_only_titles_are_omitted() {
    let listed = |name: &str, full_name: &str| {
        Window {
            number: 7,
            shown: true,
            name: name.into(),
            full_name: full_name.into(),
            width: 800,
            height: 600,
            ..Default::default()
        }
        .source(4)
    };
    assert_eq!(listed("   \t\n ", ""), None);
    assert_eq!(listed("Name", "  \u{00A0}\t "), None);
    assert_eq!(listed("  ", "Notes"), Some(Source { number: 7, width: 800, height: 600, title: "Notes".into() }));
    assert_eq!(listed("  Notes  ", ""), Some(Source { number: 7, width: 800, height: 600, title: "  Notes  ".into() }));
}

#[test]
fn screens_are_ordered_from_the_primary_one_and_from_left_to_right() {
    let monitor = |number, name: &str, primary, x, y| Monitor { number, name: name.into(), primary, x, y, width: 10, height: 10 };
    let order = |monitors| ordered(monitors).iter().map(|monitor| monitor.number).collect::<Vec<_>>();
    assert_eq!(order(vec![monitor(1, "c", false, 20, 0), monitor(2, "b", false, -10, 0), monitor(3, "a", false, 0, 0)]), [3, 2, 1]);
    assert_eq!(order(vec![monitor(1, "c", true, 20, 0), monitor(2, "b", false, -10, 0), monitor(3, "a", false, 0, 0)]), [1, 2, 3]);
    assert_eq!(order(vec![monitor(1, "b", false, 5, 5), monitor(2, "a", false, 5, 5), monitor(3, "a", false, 5, 1)]), [3, 2, 1]);
    assert_eq!(order(vec![Monitor { width: 0, ..monitor(1, "a", true, 0, 0) }, monitor(2, "b", false, 0, 0)]), [2]);
}

#[test]
fn the_list_follows_the_windows_of_the_server_from_front_to_back() {
    let fake = Fake::new();
    {
        let mut state = fake.state();
        state.atoms = vec![
            "_NET_CLIENT_LIST_STACKING", "_NET_CLIENT_LIST", "WM_STATE", "_NET_WM_WINDOW_TYPE", "_NET_WM_WINDOW_TYPE_NORMAL",
            "_NET_WM_STATE", "_NET_WM_STATE_SKIP_TASKBAR", "_NET_WM_PID", "_NET_WM_NAME", "Left",
        ];
        let numbers = |values: &[u32]| (6, 32, values.iter().flat_map(|value| long(*value)).collect::<Vec<u8>>());
        state.properties.insert((ROOT, 101), numbers(&[7, 8, 9]));
        for window in [7, 8, 9] {
            state.windows.insert(window, drawable(30, 20, 0));
            state.properties.insert((window, 102), numbers(&[1]));
        }
        state.properties.insert((7, 39), (31, 8, b"caf\xe9\0rest".to_vec()));
        state.properties.insert((8, 39), (32, 8, b"plain".to_vec()));
        state.properties.insert((8, 108), (32, 8, "Заметки".into()));
        state.properties.insert((9, 39), (31, 8, b"own".to_vec()));
        state.properties.insert((9, 107), numbers(&[std::process::id()]));
        state.monitors = vec![(109, 0, 0, 8, 4, true)];
    }
    let server = fake.connect(0).unwrap();
    let windows = server.windows(std::process::id());
    assert_eq!(windows.iter().map(|window| (window.number, window.title.as_str())).collect::<Vec<_>>(), [(8, "Заметки"), (7, "café")]);
    let records = records(server.monitors(), windows);
    let screen = [&long(109)[..], &long(8), &long(4), &[0]].concat();
    let first = [&long(8)[..], &long(30), &long(20), "Заметки".as_bytes(), &[0]].concat();
    assert!(records.starts_with(&[screen, first].concat()));
    assert_eq!(server.monitors()[0].name, "Left");
}

#[test]
fn a_server_that_is_gone_gives_nothing() {
    let (client, server) = UnixStream::pair().unwrap();
    drop(server);
    assert!(Server::new(client, 0, Vec::new(), Vec::new()).is_none());
    let mut next = Reader { connect: || None, server: None };
    assert_eq!(next.picture(&settings(), &open), None);
}

#[test]
fn a_server_that_stops_answering_is_given_up() {
    let fake = Fake::new();
    let server = fake.connect(0).unwrap();
    let held = fake.clone();
    let silence = held.state();
    let start = Instant::now();
    assert!(server.monitors().len() == 1 && !server.open.get());
    assert!(start.elapsed() < Duration::from_secs(10));
    drop(silence);
}
