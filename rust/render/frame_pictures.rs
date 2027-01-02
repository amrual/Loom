use crate::desktop::window::picture_time;
use super::{named_pictures::HostPicture, still};
use loom_render::motion::{FrameAsk, FrameInfo, FrameShown, FrameStore, MAX_KEY_BYTES, frame_key};
use safer_ffi::prelude::*;
use std::{
    borrow::Cow,
    cell::{Cell, RefCell},
    collections::{HashSet, VecDeque},
    sync::atomic::{AtomicU64, Ordering},
};

pub(super) struct Picture(pub still::DerivedImage);

impl Picture {
    pub fn empty() -> Self {
        Self(still::loom_image_derive([0u8; 4].as_slice().into(), 1, None))
    }

    pub fn slot(&self, [width, height]: [u32; 2]) -> HostPicture {
        HostPicture { id: self.0.id, width: f64::from(width), height: f64::from(height), has_tint: true, ..Default::default() }
    }
}

impl Drop for Picture {
    fn drop(&mut self) {
        if super::STORE.try_with(|_| ()).is_ok() {
            still::loom_image_close_derived(self.0);
        }
    }
}

thread_local! {
    static STORE: RefCell<FrameStore<Picture>> = RefCell::default();
    static ARRIVED: Cell<u64> = const { Cell::new(0) };
    static FORGOTTEN: Cell<u64> = const { Cell::new(0) };
    static OUTLINES: RefCell<VecDeque<(LoomFrameAsk, String)>> = const { RefCell::new(VecDeque::new()) };
    static REFUSED: RefCell<HashSet<String>> = RefCell::default();
}

pub(super) struct Reservation {
    pub picture: Picture,
    pub name: String,
    pub size: [u32; 2],
    pub ink: u32,
    pub scale: f64,
    pub shown: bool,
    arrival: Option<f64>,
}

impl Reservation {
    pub fn new(owner: u64, element: u64, name: &str, size: [u32; 2], scale: f64, ink: u32) -> Self {
        let picture = Picture::empty();
        if let Some(key) = frame_key(name).filter(|key| key.len() <= MAX_KEY_BYTES)
            && ink != 0 && picture.0.id != 0
        {
            let ask = LoomFrameAsk { kind: 4, width: size[0], height: size[1], image: picture.0, owner, element, ink, scale, ..Default::default() };
            OUTLINES.with_borrow_mut(|q| q.push_back((ask, key.to_owned())));
        }
        Self { picture, name: name.to_owned(), size, ink, scale, shown: true, arrival: None }
    }

    pub fn fade(&mut self, cycle: &mut ResidentLoop, name: &str, size: [u32; 2]) -> bool {
        if self.name != name || self.size != size { return false; }
        if self.arrival.is_none() {
            if self.ink == 0 { return false; }
            self.cancel();
            cycle.outline = self.picture.0;
            if cycle.silhouette().is_none() { return false; }
            self.arrival = Some(cycle.start);
        }
        if self.arrival.is_some_and(|start| cycle.start - start >= 0.2) { return false; }
        self.shown = true;
        cycle.outline = self.picture.0;
        cycle.arrival = self.arrival;
        true
    }

    fn cancel(&mut self) {
        if self.ink != 0 {
            self.ink = 0;
            let ask = LoomFrameAsk { kind: 5, image: self.picture.0, ..Default::default() };
            let _ = OUTLINES.try_with(|q| q.borrow_mut().push_back((ask, String::new())));
        }
    }
}

impl Drop for Reservation {
    fn drop(&mut self) {
        self.cancel();
    }
}

const PAGE_OWNER_BIT: u64 = 1 << 62;
static OWNERS: AtomicU64 = AtomicU64::new(1);

pub fn owner() -> u64 {
    OWNERS.fetch_add(1, Ordering::Relaxed)
}

pub fn page_owner(handle: u64) -> u64 {
    handle | PAGE_OWNER_BIT
}

pub fn is_page_owner_kept(owner: u64) -> bool {
    owner & PAGE_OWNER_BIT != 0 && loom_bridge::is_kept(owner & !PAGE_OWNER_BIT)
}

fn prune_closed(store: &mut FrameStore<Picture>) {
    store.close_owners(|owner| owner & PAGE_OWNER_BIT != 0 && !loom_bridge::is_kept(owner & !PAGE_OWNER_BIT));
}

pub fn arrived() -> u64 {
    ARRIVED.get()
}

pub(crate) fn is_asking() -> bool {
    STORE.with_borrow(|store| store.is_asking())
}

pub fn age() {
    STORE.with_borrow_mut(|store| {
        prune_closed(store);
        store.age(picture_time());
    });
}

#[cfg(test)]
pub fn begin(owner: u64, is_active: bool) {
    begin_with_motion(owner, is_active, false);
}

pub(super) fn begin_with_motion(owner: u64, is_active: bool, reduced: bool) {
    let (now, generation) = (picture_time(), super::GENERATION.load(Ordering::Acquire));
    STORE.with_borrow_mut(|store| {
        prune_closed(store);
        if owner & PAGE_OWNER_BIT != 0 {
            store.keep_owner(owner);
        }
        if FORGOTTEN.replace(generation) != generation {
            store.retain_pixels(|picture| still::loom_image_derived_exists(picture.0));
        }
        store.begin(owner, now, is_active, reduced);
    });
}

pub fn show(owner: u64, element: u64, name: &str, width: u32, height: u32, is_shown: bool) -> (HostPicture, FrameShown) {
    if frame_key(name).is_none_or(|key| key.len() > MAX_KEY_BYTES)
        && REFUSED.with_borrow_mut(|refused| refused.len() < 64 && refused.insert(name.chars().take(200).collect()))
    {
        eprintln!("loom: refused {name:.200}: the name is frames:KEY:loop|once|still[:option=value], KEY has no colon and at most {MAX_KEY_BYTES} bytes");
    }
    STORE.with_borrow_mut(|store| {
        let shown = store.show(owner, element, name, width, height, is_shown);
        let image = match store.pixels(owner, element) {
            Some(picture) => HostPicture { id: picture.0.id, width: f64::from(width), height: f64::from(height), has_tint: !shown.tintable, ..Default::default() },
            None => HostPicture::default(),
        };
        (image, shown)
    })
}

#[derive(Clone, Copy)]
pub(crate) struct ResidentLoop {
    owner: u64,
    element: u64,
    start: f64,
    pub outline: still::DerivedImage,
    pub tint: u32,
    pub staged_tint: u32,
    pub notified: bool,
    pub reduced: bool,
    pub restages: bool,
    pub ahead: bool,
    pub opens: bool,
    pub reports: bool,
    pub arrival: Option<f64>,
}

impl ResidentLoop {
    pub fn new(owner: u64, element: u64, reports: bool) -> Self {
        Self { owner, element, start: picture_time(), outline: Default::default(), tint: 0, staged_tint: 0, notified: false, reduced: false, restages: false, ahead: false, opens: false, reports, arrival: None }
    }

    pub fn sample_tint(self) -> u32 {
        if self.tint == 0 { return 0; }
        STORE.with_borrow(|store| if store.is_tintable(self.owner, self.element) { self.tint } else { 0 })
    }

    pub fn silhouette(self) -> Option<std::sync::Arc<gpui::RenderImage>> {
        if !still::loom_image_derived_exists(self.outline) { return None; }
        super::still(self.outline.id).filter(|image| image.size(0).width.0 > 1)
    }

    pub fn finish_outline(&mut self) {
        if self.outline.id != 0 {
            still::loom_image_close_derived(self.outline);
            self.outline = Default::default();
        }
    }

    pub fn address(self) -> (u64, u64) {
        (self.owner, self.element)
    }

    pub fn shared(self) -> bool {
        STORE.with_borrow(|store| store.shares_loop(self.owner, self.element))
    }

    pub fn retain(self) {
        STORE.with_borrow_mut(|store| store.retain_clip(self.owner, self.element));
    }

    pub fn sample(self, elapsed: f64) -> Option<(u32, f64)> {
        let (id, wait, asked) = STORE.with_borrow_mut(|store| {
            let time = self.start + elapsed;
            if self.opens && self.ahead { return Some((store.pixels(self.owner, self.element)?.0.id, f64::INFINITY, false)); }
            if self.opens && self.tint == 0 && store.starts_with_page(self.owner, self.element) { return None; }
            let started = store.start_clip(self.owner, self.element, time, !self.ahead);
            if let Some((picture, wait, asked)) = store.stream_frame(self.owner, self.element, time) {
                return Some((picture.0.id, wait, asked || started == Some(true)));
            }
            started.map(|asked| {
                let id = store.pixels(self.owner, self.element).map_or(0, |picture| picture.0.id);
                (id, f64::INFINITY, asked)
            })
        })?;
        if asked { crate::desktop::window::loom_host_signal(); }
        Some((id, wait))
    }
}

pub fn end(owner: u64) {
    STORE.with_borrow_mut(|store| store.end(owner));
}

pub fn close(owner: u64) {
    let _ = STORE.try_with(|store| store.try_borrow_mut().map(|mut store| store.close(owner)));
}

pub fn options(page: u64) -> u8 {
    loom_bridge::with_page_surface(page, |surface| {
        u8::from(surface.never_key) | u8::from(surface.gives_outlines) << 1 | u8::from(surface.reduces_motion) << 2
    }).unwrap_or_default()
}

pub(crate) fn is_opening(owner: u64, element: u64) -> bool {
    STORE.with_borrow(|store| store.is_opening(owner, element))
}

pub(crate) fn is_settled(&(owner, element): &(u64, u64)) -> bool {
    STORE.with_borrow(|store| store.is_settled(owner, element))
}

fn answered(watching: &[(u64, u64)], delivered: bool) {
    if watching.is_empty() { return; }
    if crate::desktop::window::received_frames(watching, delivered, false) { return; }
    ARRIVED.set(ARRIVED.get().wrapping_add(1));
    #[cfg(feature = "redraw_log")]
    crate::desktop::redraw_log::ask("frame_fallback", watching[0].0, 114);
    if delivered {
        crate::desktop::window::redraw_from_host(114);
    } else {
        crate::desktop::window::redraw_for(114);
    }
}

#[derive_ReprC]
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct LoomFrameAsk {
    pub kind: u32,
    pub width: u32,
    pub height: u32,
    pub first: u32,
    pub count: u32,
    pub step: u32,
    pub request: u64,
    pub key_length: u32,
    pub ink: u32,
    pub image: still::DerivedImage,
    pub owner: u64,
    pub element: u64,
    pub scale: f64,
}

#[ffi_export]
pub fn loom_frames_take_ask(mut key: c_slice::Mut<'_, u8>) -> LoomFrameAsk {
    let (mut answer, name) = match STORE.with_borrow_mut(FrameStore::take_ask) {
        None => OUTLINES.with_borrow_mut(|queue| {
            std::iter::from_fn(|| queue.pop_front())
                .find(|(ask, _)| ask.kind != 4 || still::loom_image_derived_exists(ask.image))
                .unwrap_or_default()
        }),
        Some(FrameAsk::Open { key }) => (LoomFrameAsk { kind: 1, ..Default::default() }, key),
        Some(FrameAsk::Frames { request, frame, first, count, step }) => {
            let answer = LoomFrameAsk {
                kind: 2,
                request,
                width: frame.width,
                height: frame.height,
                first: first as u32,
                count: count as u32,
                step: step as u32,
                ..Default::default()
            };
            (answer, frame.key)
        }
        Some(FrameAsk::Close { key }) => (LoomFrameAsk { kind: 3, ..Default::default() }, key),
    };
    let length = name.len().min(key.len());
    key[..length].copy_from_slice(&name.as_bytes()[..length]);
    answer.key_length = length as u32;
    answer
}

fn text<'a>(key: &'a c_slice::Ref<'_, u8>) -> &'a str {
    std::str::from_utf8(key).unwrap_or_default()
}

#[ffi_export]
pub fn loom_frames_opened(key: c_slice::Ref<'_, u8>, width: u32, height: u32, frames: u32, rate: u32, tintable: bool) {
    let info = FrameInfo { width, height, frames: frames as usize, rate, tintable };
    let watching = STORE.with_borrow_mut(|store| {
        store.opened(text(&key), info);
        store.watching(text(&key))
    });
    answered(&watching, false);
}

#[ffi_export]
pub fn loom_frames_deliver(ask: LoomFrameAsk, row_bytes: u32, bytes: c_slice::Ref<'_, u8>) -> bool {
    if ask.kind == 4 {
        if row_bytes % 4 != 0 || !still::replace_outline(ask.image, row_bytes / 4, &bytes) { return false; }
        crate::desktop::window::received_frames(&[(ask.owner, ask.element)], false, true);
        return true;
    }
    let request = ask.request;
    let row_bytes = row_bytes as usize;
    let (accepted, retained, watching) = STORE.with_borrow_mut(|store| {
        let watching = store.awaiting(request);
        let pending = store.retained_request(request);
        let accepted = store.deliver_animation(request, row_bytes, &bytes, |frame, pixels| {
            let row = frame.width as usize * 4;
            let tight: Cow<'_, [u8]> = if row_bytes == row {
                pixels.into()
            } else {
                let lines = pixels.chunks_exact(row_bytes);
                let mut tight = Vec::with_capacity(lines.len() * row);
                for line in lines {
                    tight.extend_from_slice(&line[..row]);
                }
                Cow::Owned(tight)
            };
            let image = still::derived(tight, frame.width);
            (image.id != 0).then(|| Picture(image))
        }, |a, b| {
            let (Some(a), Some(b)) = (super::still(a.0.id), super::still(b.0.id)) else { return false };
            a.as_bytes(0).is_some_and(|bytes| b.as_bytes(0) == Some(bytes))
        });
        (accepted, accepted && pending.is_some_and(|(owner, element)| store.retain_clip(owner, element)), watching)
    });
    if !retained { answered(&watching, accepted); }
    accepted
}

#[cfg(test)]
pub fn answer_two_frames() {
    answer_frames(2, 10);
}

#[cfg(test)]
pub fn answer_frames(frames: u32, rate: u32) {
    loop {
        let mut key = [0u8; 16];
        let ask = loom_frames_take_ask(key.as_mut_slice().into());
        match ask.kind {
            1 => loom_frames_opened(key[..ask.key_length as usize].into(), 16, 16, frames, rate, key.starts_with(b"ink")),
            2 => {
                let mut pixels = Vec::new();
                for at in 0..ask.count {
                    let odd = if key.starts_with(b"ink") { [0; 4] } else { [255, 0, 0, 255] };
                    let colour = if (ask.first + at * ask.step) % 2 == 0 { [0, 255, 0, 255] } else { odd };
                    pixels.extend(colour.repeat(ask.width as usize * ask.height as usize));
                }
                assert!(loom_frames_deliver(ask, ask.width * 4, pixels.as_slice().into()));
            }
            0 => return,
            _ => {}
        }
    }
}

#[test]
fn outlines_follow_the_visible_reservation_and_never_replace_a_real_frame() {
    use super::media_players::MediaPlayers;
    let _guard = super::tests::exclusive();
    super::reset();
    let mut players = MediaPlayers::default();
    players.options = 2;
    let mut key = [0u8; 128];
    let mut ask = || loom_frames_take_ask(key.as_mut_slice().into());
    let show = |players: &mut MediaPlayers, name: &str, now: f64, ink| {
        players.begin(now, true, [9].into_iter());
        let mut slot = players.frame_picture(9, 0, name, [16, 16], false, true);
        if slot.id == 0 { slot = players.reserve_frame(9, name, [16, 16], 1., ink, false, true); }
        players.finish_frames();
        slot.id
    };
    let first = show(&mut players, "frames:pending:still", 0., 0x101010ff);
    assert_eq!(ask().kind, 1);
    let old = ask();
    assert_eq!((old.kind, old.image.id, old.ink), (4, first, 0x101010ff));
    let second = show(&mut players, "frames:fresh:still", 0.1, 0xffffffff);
    assert_eq!(ask().kind, 1);
    assert_eq!(ask().kind, 3);
    assert_eq!(ask().kind, 5);
    let fresh = ask();
    assert_eq!((fresh.kind, fresh.ink, fresh.image.id), (4, 0xffffffff, second));
    let bytes = [255u8; 16 * 16 * 4];
    assert!(!loom_frames_deliver(old, 64, bytes.as_slice().into()));
    assert!(loom_frames_deliver(fresh, 64, bytes.as_slice().into()));
    assert!(still::loom_image_visible(second));
    loom_frames_opened(b"fresh".as_slice().into(), 16, 16, 1, 30, false);
    assert_eq!(show(&mut players, "frames:fresh:still", 0.2, 0xffffffff), second);
    let batch = ask();
    assert_eq!(batch.kind, 2);
    assert!(loom_frames_deliver(batch, 64, bytes.as_slice().into()));
    crate::desktop::window::set_test_time(Some(1.));
    assert_ne!(show(&mut players, "frames:fresh:still", 0.3, 0xffffffff), second);
    assert_eq!(ask().kind, 5);
    assert!(!loom_frames_deliver(fresh, 64, bytes.as_slice().into()));
    assert_eq!(ask().kind, 0);
    for (time, fading) in [(1., true), (1.19, true), (1.21, false)] {
        crate::desktop::window::set_test_time(Some(time));
        assert_ne!(show(&mut players, "frames:fresh:still", time, 0xffffffff), second);
        let mut staged = false;
        players.retain_loops(|_| true, |_, cycle, _| {
            assert!(cycle.restages);
            assert_eq!(cycle.arrival, Some(1.));
            assert_eq!(cycle.outline.id, second);
            staged = true;
            true
        });
        assert_eq!(staged, fading);
        assert!(!players.moves());
        assert_eq!(ask().kind, 0);
    }
    crate::desktop::window::set_test_time(None);
}

#[test]
fn reduced_motion_holds_a_loop_but_lets_a_sticker_play_once() {
    use super::media_players::MediaPlayers;
    let _guard = super::tests::exclusive();
    super::reset();
    let mut players = MediaPlayers::default();
    let turn = |players: &mut MediaPlayers, name: &str, now: f64, reduced: bool| {
        crate::desktop::window::set_test_time(Some(now));
        players.options = u8::from(reduced) << 2;
        players.begin(now, true, [9].into_iter());
        let id = players.frame_picture(9, 0, name, [16, 16], false, true).id;
        if id == 0 { players.reserve_frame(9, name, [16, 16], 1., 0, false, true); }
        players.finish_frames();
        let mut staged = false;
        players.retain_loops(|_| true, |_, _, _| { staged = true; true });
        answer_frames(180, 60);
        (id, staged)
    };
    let name = "frames:app.duck_empty:loop";
    let opening = turn(&mut players, name, 0., true);
    turn(&mut players, name, 0., true);
    let first = turn(&mut players, name, 0., true);
    assert_ne!(first.0, 0);
    let later = turn(&mut players, name, 0.05, true);
    assert_eq!(later, (first.0, false));
    assert_eq!(opening, (0, false));
    assert!(turn(&mut players, name, 1., false).1);
    assert!(turn(&mut players, "frames:app.duck_empty:once", 2., true).1);
    crate::desktop::window::set_test_time(None);
}

#[test]
fn a_kept_sticker_of_a_row_ahead_waits_for_its_file_in_its_own_place() {
    use super::media_players::MediaPlayers;
    let _guard = super::tests::exclusive();
    super::reset();
    let mut players = MediaPlayers::default();
    let turn = |players: &mut MediaPlayers, now: f64, shown: Option<bool>| {
        crate::desktop::window::set_test_time(Some(now));
        players.begin(now, true, [9].into_iter());
        let id = shown.map_or(0, |in_view| players.frame_picture(9, 0, "frames:k:once", [16, 16], false, in_view).id);
        players.finish_frames();
        age();
        let mut cycle = None;
        players.retain_loops(|_| true, |_, found, _| { cycle = Some(found); true });
        (id, cycle)
    };
    for _ in 0..2 {
        turn(&mut players, 0., Some(true));
        answer_two_frames();
    }
    let (first, _) = turn(&mut players, 0., Some(true));
    assert_ne!(first, 0);
    for now in [1., 4., 8.] { turn(&mut players, now, None); }
    let (kept, ahead) = turn(&mut players, 9., Some(false));
    assert_eq!(kept, first);
    let ahead = ahead.unwrap();
    assert!(ahead.opens && ahead.ahead);
    assert_eq!(ahead.sample(0.), Some((first, f64::INFINITY)));
    answer_two_frames();
    assert_eq!(ahead.sample(0.5), Some((first, f64::INFINITY)));
    let (seen, playing) = turn(&mut players, 10., Some(true));
    assert_eq!(seen, first);
    answer_two_frames();
    let (next, wait) = playing.unwrap().sample(0.11).unwrap();
    assert!(next != first && next != 0 && wait > 0.);
    crate::desktop::window::set_test_time(None);
}
