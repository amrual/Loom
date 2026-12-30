use super::{frame_pictures, named_pictures::HostPicture, loom_image_duration, loom_image_frame_count, loom_image_frame_starts, loom_image_state};
use loom_render::motion::{MediaClock, MediaEvent, MediaSource, MediaTimeline};
use loom_render::page_images::PageImages;
use std::collections::{HashMap, HashSet, VecDeque};

struct AnimatedImage {
    slot: usize,
    handle: u32,
    stamp: u32,
}

#[derive(Default)]
struct Player {
    image: u32,
    ticket: u64,
    frame: usize,
    stamp: u32,
    clock: MediaClock,
    turn: u64,
}

#[derive(Default)]
pub struct MediaPlayers {
    session: u64,
    players: HashMap<u64, Player>,
    animated: Vec<AnimatedImage>,
    timelines: HashMap<u32, (u64, MediaTimeline)>,
    events: VecDeque<(u32, MediaEvent)>,
    turn: u64,
    now: f64,
    is_active: bool,
    moves: bool,
    loops: Vec<(u32, frame_pictures::ResidentLoop, bool)>,
    reserved: HashMap<u64, frame_pictures::Picture>,
    retained: bool,
    generation: u64,
    owner: u64,
    pub never_key: bool,
    frames: HashMap<u64, u32>,
    shown: HashSet<u64>,
    arrived: u64,
}

impl Drop for MediaPlayers {
    fn drop(&mut self) {
        if self.owner != 0 {
            frame_pictures::close(self.owner);
        }
    }
}

impl MediaPlayers {
    pub fn prepare(&mut self, session: u64, images: &PageImages) {
        if self.session != session {
            self.players.clear();
            self.timelines.clear();
            self.events.clear();
            self.session = session;
        }
        self.animated.clear();
        for (slot, pictures) in images.placed_pictures().enumerate() {
            let mut previous = 0;
            for picture in pictures {
                let handle = picture.handle;
                if handle != previous && super::read(handle, |m| m.frames > 1 && m.duration > 0.) {
                    self.animated.push(AnimatedImage { slot, handle, stamp: 0 });
                }
                previous = handle;
            }
        }
    }

    pub fn begin(&mut self, now: f64, is_active: bool, elements: impl Iterator<Item = u64>) {
        if !self.players.is_empty() {
            let mut elements = elements;
            let mut live = None;
            let (turn, last) = (self.turn, self.now);
            let mut changed = false;
            self.players.retain(|element, player| {
                if player.turn == turn {
                    if loom_image_state(player.image) != 1
                        || super::read(player.image, |m| (m.ticket, m.stamp)) != (player.ticket, player.stamp)
                    {
                        changed = true;
                    }
                    return true;
                }
                changed = true;
                player.clock.leave_sight(last);
                live.get_or_insert_with(|| elements.by_ref().collect::<HashSet<_>>()).contains(element)
            });
            if changed {
                self.generation = self.generation.wrapping_add(1);
            }
            let players = &self.players;
            self.timelines.retain(|image, _| players.values().any(|player| player.image == *image));
        }
        self.turn += 1;
        (self.now, self.is_active, self.moves) = (now, is_active, false);
        self.arrived = frame_pictures::arrived();
        self.shown.clear();
        self.loops.clear();
        self.retained = false;
        if self.owner != 0 {
            frame_pictures::begin(self.owner, is_active || self.never_key);
        }
    }

    pub fn frame_picture(&mut self, element: u64, instance: u32, name: &str, [width, height]: [u32; 2], emits: bool, in_view: bool) -> HostPicture {
        if self.owner == 0 {
            self.owner = frame_pictures::owner();
            frame_pictures::begin(self.owner, self.is_active || self.never_key);
        }
        let (image, shown) = frame_pictures::show(self.owner, element, name, width, height);
        if emits {
            self.events.extend(shown.events.into_iter().map(|event| (instance, event)));
        }
        if self.frames.insert(element, image.id) != Some(image.id) {
            self.generation = self.generation.wrapping_add(1);
        }
        self.shown.insert(element);
        if shown.moves && (emits || !shown.identical_frames) {
            if !emits && image.id != 0 {
                self.loops.push((image.id, frame_pictures::ResidentLoop::new(self.owner, element), in_view));
            } else {
                self.moves = true;
            }
        }
        image
    }

    pub(crate) fn reserve_frame(&mut self, element: u64, name: &str, size: [u32; 2]) -> HostPicture {
        if !(self.is_active || self.never_key)
            || !MediaSource::read(name).is_some_and(|source| source.has("loop") && !source.has("tint") && !source.has("paused"))
        {
            return HostPicture::default();
        }
        let image = self.reserved.entry(element).or_insert_with(|| {
            self.generation = self.generation.wrapping_add(1);
            frame_pictures::Picture::empty()
        }).slot(size);
        if image.id != 0 {
            self.loops.push((image.id, frame_pictures::ResidentLoop::new(self.owner, element), true));
        }
        image
    }

    pub fn effect_picture(&mut self, number: u64, name: &str, size: [u32; 2]) -> (HostPicture, bool, bool) {
        let before = self.events.len();
        let image = self.frame_picture(number, 0, name, size, true, true);
        let (mut has_ended, mut has_failed) = (false, false);
        for (_, event) in self.events.drain(before..) {
            has_ended |= matches!(event, MediaEvent::Ended { .. });
            has_failed |= matches!(event, MediaEvent::Failed);
        }
        (image, has_ended, has_failed)
    }

    pub fn finish_frames(&mut self) {
        if self.owner == 0 {
            frame_pictures::age();
            return;
        }
        let shown = &self.shown;
        self.frames.retain(|element, _| shown.contains(element));
        self.reserved.retain(|element, _| self.frames.get(element) == Some(&0));
        frame_pictures::end(self.owner);
    }

    pub fn time(&mut self, element: u64, instance: u32, name: &str, image: u32, emits: bool) -> f64 {
        let frames = loom_image_frame_count(image) as usize;
        let own = MediaSource::read(name).filter(MediaSource::controls_playback);
        let is_own = own.is_some();
        let source = own.or_else(|| MediaSource::read("media:loop").filter(|_| frames > 1));
        let Some(source) = source.filter(|_| loom_image_state(image) == 1) else { return 0. };
        let (ticket, stamp) = super::read(image, |m| (m.ticket, m.stamp));
        let duration = loom_image_duration(image);
        let (known_ticket, timeline) = self.timelines.entry(image).or_default();
        if *known_ticket != ticket || timeline.starts.len() != frames || timeline.duration != duration {
            let mut starts = vec![0.; frames];
            loom_image_frame_starts(image, starts.as_mut_slice().into());
            *known_ticket = ticket;
            *timeline = MediaTimeline { starts, duration };
        }
        let player = self.players.entry(element).or_default();
        if player.image == image && player.ticket != ticket {
            player.clock = MediaClock::default();
        }
        let shown = player.clock.show(&source, timeline, self.now, self.is_active);
        if is_own && emits {
            self.events.extend(shown.events.into_iter().map(|event| (instance, event)));
        }
        if (player.image, player.ticket, player.frame, player.stamp) != (image, ticket, shown.frame, stamp) {
            (player.image, player.ticket, player.frame, player.stamp) = (image, ticket, shown.frame, stamp);
            self.generation = self.generation.wrapping_add(1);
        }
        player.turn = self.turn;
        self.moves |= shown.moves;
        timeline.time(shown.frame)
    }

    pub fn take_event(&mut self) -> Option<(u32, MediaEvent)> {
        self.events.pop_front()
    }

    pub fn advance_images(&mut self, images: &mut PageImages) {
        for image in &mut self.animated {
            if !images.set_picture_time(image.slot, image.handle, self.now) {
                continue;
            }
            self.moves = true;
            let (stamp, needs_frame) = super::read(image.handle, |m| {
                (m.stamp, m.needs(super::playback_tick(self.now, m.duration)))
            });
            if image.stamp != stamp || needs_frame {
                image.stamp = stamp;
                self.generation = self.generation.wrapping_add(1);
            }
        }
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub(crate) fn retain_loops(&mut self, is_staged: impl Fn(u32) -> bool, mut play: impl FnMut(u32, frame_pictures::ResidentLoop, f64) -> bool) {
        let mut playing = HashSet::new();
        self.retained = !self.moves && self.loops.iter().all(|&(id, cycle, in_view)| {
            if !in_view && !is_staged(id) { return true; }
            if !playing.insert(id) { return cycle.shared(); }
            if self.reserved.contains_key(&cycle.address().1) { return play(id, cycle, f64::INFINITY); }
            cycle.sample(0.).is_some_and(|(current, wait)| play(id, cycle, if current == id { wait } else { 0. }))
        });
    }

    pub fn moves(&self) -> bool {
        self.moves || !self.retained && self.loops.iter().any(|(_, cycle, _)| !self.reserved.contains_key(&cycle.address().1))
    }

    pub fn waits(&self, is_active: bool) -> bool {
        !self.moves && self.loops.is_empty()
            && (self.frames.is_empty() || self.arrived == frame_pictures::arrived() && self.is_active == is_active)
            && (self.players.is_empty() || self.is_active == is_active)
            && self.players.values().all(|p| {
                p.turn != self.turn
                    || loom_image_state(p.image) == 1
                        && super::read(p.image, |m| (m.ticket, m.stamp)) == (p.ticket, p.stamp)
            })
    }
}

#[test]
fn players_read_every_frame_time_and_keep_only_the_shown_timeline() {
    use super::{loom_image_close, loom_image_open, tests};
    let _guard = tests::exclusive();
    super::reset();
    let open = |name| {
        let path = safer_ffi::char_p::new(tests::fixture(name));
        let id = loom_image_open(path.as_ref());
        tests::wait_until(|| loom_image_state(id) == 1);
        id
    };
    let pin = open("anim_pin.json");
    let wave = open("sample.gif");
    let mut players = MediaPlayers::default();
    players.begin(0., true, [7].into_iter());
    players.time(7, 0, "lottie:pin", pin, false);
    let initial = &players.timelines[&pin].1;
    assert_eq!(initial.starts.len(), 3600);
    assert!((initial.starts[1800] - 30.).abs() <= 1e-6);
    assert!((initial.duration - 60.).abs() <= 1e-6);
    for now in [0., 1.] {
        players.begin(now, true, [7].into_iter());
        players.time(7, 0, "gif:wave", wave, false);
    }
    assert_eq!(players.timelines.len(), 1);
    assert_eq!(players.timelines[&wave].1.starts, [0., 0.1, 0.3, 0.6]);
    loom_image_close(pin);
    loom_image_close(wave);
}
