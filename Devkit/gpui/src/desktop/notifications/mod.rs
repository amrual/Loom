mod call;
mod delivery;
mod pictures;
mod signals;
mod store;
#[cfg(test)]
mod tests;

use super::{
    activation::{self, Alerts},
    bus::{self, BUS},
    sound_theme::{notification_file, play_notification_sound},
};
pub(in crate::desktop) use call::is_file;
use call::{Action, Call, Capabilities, DEFAULT_SOUND, Hint, OwnedReply, OwnedRequest};
use loom_strings::canonical;
use pictures::Picture;
use safer_ffi::prelude::*;
use std::{
    collections::{BTreeSet, HashMap},
    io, ptr,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicU32, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};
use store::{Command, Key, Response, Store, StoreEvent, Update};
use zbus::{
    blocking::{Connection, fdo::DBusProxy},
    message::{Flags, Message, Type},
    zvariant::Value,
};

const SERVICE: &str = "org.freedesktop.Notifications";
const PATH: &str = "/org/freedesktop/Notifications";
const BODY_LIMIT: usize = 1 << 20;
const TEXT_LIMIT: usize = 64 << 10;
const COUNT_LIMIT: usize = 256;
const SOUND_PAUSE: Duration = Duration::from_millis(500);

#[derive_ReprC]
#[repr(u32)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LoomNotificationEventKind {
    #[default]
    Connecting,
    Ready,
    Unavailable,
    Completed,
    Delivered,
    Opened,
    Dismissed,
    Replied,
    Released,
    Sync,
    Lost,
}

#[derive_ReprC]
#[repr(u32)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LoomNotificationStatus {
    #[default]
    Ok,
    Unavailable,
    Rejected,
    Cancelled,
}

#[derive_ReprC]
#[repr(C)]
pub struct LoomNotificationEvent {
    pub(super) kind: LoomNotificationEventKind,
    pub(super) connection: u32,
    pub(super) ticket: u64,
    pub(super) status: LoomNotificationStatus,
    pub(super) text: Option<char_p::Raw>,
    pub(super) tickets: *const u64,
    pub(super) pending_count: usize,
    pub(super) delivered_count: usize,
}

#[derive_ReprC]
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LoomNotificationRange {
    pub(super) start: usize,
    pub(super) end: usize,
}

#[derive_ReprC]
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct LoomNotificationPost {
    pub(super) has_account: bool,
    pub(super) account: i64,
    pub(super) identifier: LoomNotificationRange,
    pub(super) title: LoomNotificationRange,
    pub(super) subtitle: LoomNotificationRange,
    pub(super) body: LoomNotificationRange,
    pub(super) sound: LoomNotificationRange,
    pub(super) dismiss: LoomNotificationRange,
    pub(super) reply_title: LoomNotificationRange,
    pub(super) reply_placeholder: LoomNotificationRange,
    pub(super) reply_submit: LoomNotificationRange,
    pub(super) has_subtitle: bool,
    pub(super) has_sound: bool,
    pub(super) has_dismiss: bool,
    pub(super) has_reply: bool,
    pub(super) image_width: u32,
    pub(super) image_height: u32,
}

#[derive_ReprC]
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LoomNotificationSendResult {
    pub(super) ticket: u64,
    pub(super) status: LoomNotificationStatus,
}

type Receive = Arc<dyn Fn(u32, Event) + Send + Sync>;

#[derive(Clone)]
struct Listener {
    connection: u32,
    receive: Receive,
}

impl Listener {
    fn tell(&self, event: Event) {
        (self.receive)(self.connection, event);
    }

    fn tell_all(&self, events: Vec<Event>) {
        for event in events {
            self.tell(event);
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Event {
    Connecting,
    Ready,
    Unavailable,
    Completed { ticket: u64, status: LoomNotificationStatus },
    Delivered(u64),
    Opened(u64),
    Dismissed(u64),
    Replied(u64, String),
    Released(u64),
    Sync { pending: Vec<u64>, delivered: Vec<u64> },
    Lost,
}

impl Event {
    fn send(self, connection: u32, receive: extern "C" fn(LoomNotificationEvent)) {
        let mut ticket = 0;
        let mut status = LoomNotificationStatus::Ok;
        let mut text = None;
        let mut tickets = Vec::new();
        let mut pending_count = 0;
        let mut delivered_count = 0;
        let kind = match self {
            Self::Connecting => LoomNotificationEventKind::Connecting,
            Self::Ready => LoomNotificationEventKind::Ready,
            Self::Unavailable => LoomNotificationEventKind::Unavailable,
            Self::Completed { ticket: id, status: outcome } => {
                ticket = id;
                status = outcome;
                LoomNotificationEventKind::Completed
            }
            Self::Delivered(id) => {
                ticket = id;
                LoomNotificationEventKind::Delivered
            }
            Self::Opened(id) => {
                ticket = id;
                LoomNotificationEventKind::Opened
            }
            Self::Dismissed(id) => {
                ticket = id;
                LoomNotificationEventKind::Dismissed
            }
            Self::Replied(id, value) => {
                ticket = id;
                text = char_p::Box::try_from(value).ok();
                LoomNotificationEventKind::Replied
            }
            Self::Released(id) => {
                ticket = id;
                LoomNotificationEventKind::Released
            }
            Self::Sync { pending, delivered } => {
                pending_count = pending.len();
                delivered_count = delivered.len();
                tickets.reserve(pending_count + delivered_count);
                tickets.extend_from_slice(&pending);
                tickets.extend_from_slice(&delivered);
                LoomNotificationEventKind::Sync
            }
            Self::Lost => LoomNotificationEventKind::Lost,
        };
        receive(LoomNotificationEvent {
            kind,
            connection,
            ticket,
            status,
            text: text.as_ref().map(|value| value.as_ref().into()),
            tickets: if tickets.is_empty() { ptr::null() } else { tickets.as_ptr() },
            pending_count,
            delivered_count,
        });
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct RawImage {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

struct PostInput {
    account: Option<i64>,
    identifier: String,
    request: OwnedRequest,
    image: Option<RawImage>,
}

struct QueuedPost {
    ticket: u64,
    key: Key,
    request: OwnedRequest,
    image: Option<RawImage>,
}

struct SentPost {
    post_ticket: u64,
    key: Key,
    request: OwnedRequest,
    image: Option<RawImage>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Server {
    Connecting { generation: u64 },
    Ready(Capabilities),
    Unavailable,
}

trait Backend {
    fn get_capabilities(&mut self, generation: u64) -> bool;
    fn get_inhibited(&mut self, generation: u64, sound: String, inhibitions_cap: bool) -> bool;
    fn notify(&mut self, ticket: u64, replaces: u32, call: &Call) -> bool;
    fn close(&mut self, id: u32);
    fn play_sound(&mut self, sound: &str, default_sound: &str);
    fn make_picture(&mut self, width: u32, height: u32, rgba: &[u8]) -> Option<Picture>;
    fn now(&self) -> Instant;
}

struct Center<B: Backend> {
    backend: B,
    server: Server,
    generation: u64,
    last_post_ticket: u64,
    store: Store,
    held: Vec<(u64, bool)>,
    post_for_store: HashMap<u64, u64>,
    pictures: HashMap<u64, Picture>,
    queued: Vec<QueuedPost>,
    sent: HashMap<u64, SentPost>,
    last_sound: Option<Instant>,
    sound_pause: Duration,
}

impl<B: Backend> Center<B> {
    fn new(backend: B, sound_pause: Duration) -> Self {
        Self {
            backend,
            server: Server::Connecting { generation: 0 },
            generation: 0,
            last_post_ticket: 0,
            store: Store::default(),
            held: Vec::new(),
            post_for_store: HashMap::new(),
            pictures: HashMap::new(),
            queued: Vec::new(),
            sent: HashMap::new(),
            last_sound: None,
            sound_pause,
        }
    }

    fn begin_connect(&mut self) -> (u64, bool) {
        self.generation += 1;
        let current = self.generation;
        self.server = Server::Connecting { generation: current };
        (current, self.backend.get_capabilities(current))
    }

    fn next_post_ticket(&mut self) -> Option<u64> {
        let ticket = self.last_post_ticket.checked_add(1)?;
        self.last_post_ticket = ticket;
        Some(ticket)
    }

    fn post_ticket(&self, store_ticket: u64) -> Option<u64> {
        self.post_for_store.get(&store_ticket).copied()
    }

    fn pending_tickets(&self) -> Vec<u64> {
        let mut tickets: Vec<u64> = self.store.pending().into_iter().filter_map(|t| self.post_ticket(t)).collect();
        tickets.extend(self.queued.iter().map(|post| post.ticket));
        tickets
    }

    fn delivered_tickets(&self) -> Vec<u64> {
        self.store.delivered().into_iter().filter_map(|t| self.post_ticket(t)).collect()
    }

    fn push_sync(&self, events: &mut Vec<Event>) {
        events.push(Event::Sync { pending: self.pending_tickets(), delivered: self.delivered_tickets() });
    }

    fn sync_held(&mut self, events: &mut Vec<Event>) {
        let next = self.store.held();
        for &(store_ticket, shown) in &self.held {
            match next.binary_search_by_key(&store_ticket, |now| now.0) {
                Err(_) => {
                    self.pictures.remove(&store_ticket);
                    if let Some(post_ticket) = self.post_for_store.remove(&store_ticket)
                        && !self.queued.iter().any(|post| post.ticket == post_ticket)
                    {
                        events.push(Event::Released(post_ticket));
                    }
                }
                Ok(i) if shown && !next[i].1 => {
                    self.pictures.remove(&store_ticket);
                }
                Ok(_) => {}
            }
        }
        self.held = next;
    }

    fn apply_update(&mut self, update: Update, call: Option<&Call>, events: &mut Vec<Event>) -> bool {
        for store_ticket in &update.superseded {
            if let Some(post) = self.sent.get_mut(store_ticket) {
                post.image = None;
            }
        }
        for event in update.events {
            match event {
                StoreEvent::Delivered(store_ticket) => {
                    if let Some(ticket) = self.post_ticket(store_ticket) {
                        events.push(Event::Delivered(ticket));
                    }
                }
                StoreEvent::Response(store_ticket, Response::Opened) => {
                    if let Some(ticket) = self.post_ticket(store_ticket) {
                        events.push(Event::Opened(ticket));
                    }
                }
                StoreEvent::Response(store_ticket, Response::Dismissed) => {
                    if let Some(ticket) = self.post_ticket(store_ticket) {
                        events.push(Event::Dismissed(ticket));
                    }
                }
                StoreEvent::Response(store_ticket, Response::Replied(text)) => {
                    if let Some(ticket) = self.post_ticket(store_ticket) {
                        events.push(Event::Replied(ticket, text));
                    }
                }
            }
        }
        let mut notify_ok = true;
        for command in update.commands {
            match command {
                Command::Notify { ticket, replaces } => {
                    if let Some(call) = call {
                        notify_ok = self.backend.notify(ticket, replaces, call);
                    }
                }
                Command::Close(id) => self.backend.close(id),
            }
        }
        notify_ok
    }

    fn submit_ready(&mut self, post: QueuedPost, caps: Capabilities, events: &mut Vec<Event>) -> bool {
        let mut call = Call::new(post.request.as_ref(), caps);
        let picture = post.image.as_ref().and_then(|image| self.backend.make_picture(image.width, image.height, &image.rgba));
        if let Some(picture) = &picture {
            call.hints.insert("image-path", Hint::Text(picture.uri().into()));
        }
        let offered: Vec<Action> = call.actions.iter().map(|(action, _)| *action).collect();
        let Some(update) = self.store.post(post.key.clone(), &offered) else {
            return false;
        };
        let Some(Command::Notify { ticket: store_ticket, .. }) = update.commands.first().copied() else {
            return false;
        };
        self.post_for_store.insert(store_ticket, post.ticket);
        if let Some(picture) = picture {
            self.pictures.insert(store_ticket, picture);
        }
        self.sent.insert(store_ticket, SentPost { post_ticket: post.ticket, key: post.key, request: post.request, image: post.image });
        let sent = self.apply_update(update, Some(&call), events);
        if !sent {
            let rollback = self.store.fail(store_ticket);
            self.apply_update(rollback, None, events);
            self.sent.remove(&store_ticket);
            self.pictures.remove(&store_ticket);
            self.post_for_store.remove(&store_ticket);
            return false;
        }
        true
    }

    fn send(&mut self, input: PostInput) -> (LoomNotificationSendResult, Vec<Event>) {
        let mut events = Vec::new();
        match self.server {
            Server::Unavailable => (LoomNotificationSendResult { ticket: 0, status: LoomNotificationStatus::Unavailable }, events),
            Server::Connecting { .. } => {
                let Some(ticket) = self.next_post_ticket() else {
                    return (LoomNotificationSendResult { ticket: 0, status: LoomNotificationStatus::Rejected }, events);
                };
                let key = Key::new(input.account, &input.identifier);
                let previous = self.queued.iter().position(|post| post.key == key);
                self.queued.push(QueuedPost { ticket, key, request: input.request, image: input.image });
                if let Some(index) = previous {
                    let old = self.queued.remove(index);
                    events.push(Event::Completed { ticket: old.ticket, status: LoomNotificationStatus::Cancelled });
                    events.push(Event::Released(old.ticket));
                }
                self.push_sync(&mut events);
                (LoomNotificationSendResult { ticket, status: LoomNotificationStatus::Ok }, events)
            }
            Server::Ready(caps) => {
                let Some(ticket) = self.next_post_ticket() else {
                    return (LoomNotificationSendResult { ticket: 0, status: LoomNotificationStatus::Rejected }, events);
                };
                let post = QueuedPost { ticket, key: Key::new(input.account, &input.identifier), request: input.request, image: input.image };
                let ok = self.submit_ready(post, caps, &mut events);
                self.sync_held(&mut events);
                self.push_sync(&mut events);
                if ok {
                    (LoomNotificationSendResult { ticket, status: LoomNotificationStatus::Ok }, events)
                } else {
                    (LoomNotificationSendResult { ticket: 0, status: LoomNotificationStatus::Rejected }, events)
                }
            }
        }
    }

    fn on_capabilities(&mut self, generation: u64, names: Option<Vec<String>>) -> Vec<Event> {
        if !matches!(self.server, Server::Connecting { generation: current } if current == generation) {
            return Vec::new();
        }
        let mut events = Vec::new();
        let caps = names.as_deref().map(Capabilities::from_names);
        self.server = caps.map(Server::Ready).unwrap_or(Server::Unavailable);
        events.push(if caps.is_some() { Event::Ready } else { Event::Unavailable });
        let queued = std::mem::take(&mut self.queued);
        match caps {
            Some(caps) => {
                for post in queued {
                    let ticket = post.ticket;
                    if !self.submit_ready(post, caps, &mut events) {
                        events.push(Event::Completed { ticket, status: LoomNotificationStatus::Rejected });
                        events.push(Event::Released(ticket));
                    }
                }
            }
            None => {
                for post in queued {
                    events.push(Event::Completed { ticket: post.ticket, status: LoomNotificationStatus::Unavailable });
                    events.push(Event::Released(post.ticket));
                }
            }
        }
        self.sync_held(&mut events);
        self.push_sync(&mut events);
        events
    }

    fn on_notify_reply(&mut self, store_ticket: u64, id: u32) -> Vec<Event> {
        let mut events = Vec::new();
        let update = self.store.acknowledge(store_ticket, id);
        self.apply_update(update, None, &mut events);
        if let Some(post) = self.sent.remove(&store_ticket) {
            if id != 0 {
                self.maybe_play_sound(post.request.sound.as_deref());
            }
            let status = if id == 0 { LoomNotificationStatus::Rejected } else { LoomNotificationStatus::Ok };
            events.push(Event::Completed { ticket: post.post_ticket, status });
        }
        self.sync_held(&mut events);
        self.push_sync(&mut events);
        events
    }

    fn maybe_play_sound(&mut self, sound: Option<&str>) {
        let Server::Ready(caps) = self.server else { return };
        if caps.sound {
            return;
        }
        let Some(sound) = sound else { return };
        if !self.backend.get_inhibited(self.generation, sound.to_owned(), caps.inhibitions) {
            self.on_inhibited(self.generation, sound.to_owned(), caps.inhibitions, None);
        }
    }

    fn on_inhibited(&mut self, generation: u64, sound: String, inhibitions_cap: bool, inhibited: Option<bool>) {
        if self.generation != generation || inhibited.unwrap_or(inhibitions_cap) {
            return;
        }
        let now = self.backend.now();
        if let Some(last) = self.last_sound
            && now.saturating_duration_since(last) < self.sound_pause
        {
            return;
        }
        self.last_sound = Some(now);
        self.backend.play_sound(&sound, DEFAULT_SOUND);
    }

    fn on_closed(&mut self, id: u32) -> Vec<Event> {
        let mut events = Vec::new();
        self.store.closed(id);
        self.sync_held(&mut events);
        self.push_sync(&mut events);
        events
    }

    fn on_invoked(&mut self, id: u32, action: &str) -> Vec<Event> {
        let mut events = Vec::new();
        let update = self.store.invoked(id, action);
        self.apply_update(update, None, &mut events);
        self.sync_held(&mut events);
        self.push_sync(&mut events);
        events
    }

    fn on_replied(&mut self, id: u32, text: &str) -> Vec<Event> {
        let mut events = Vec::new();
        let update = self.store.replied(id, text);
        self.apply_update(update, None, &mut events);
        self.sync_held(&mut events);
        self.push_sync(&mut events);
        events
    }

    fn remove_pending(&mut self, identifiers: &[&str]) -> Vec<Event> {
        let mut events = Vec::new();
        let cancelled = self.store.cancel_pending(identifiers);
        let mut completed = Vec::new();
        for store_ticket in cancelled.tickets {
            if let Some(post) = self.sent.remove(&store_ticket) {
                completed.push(post.post_ticket);
            }
        }
        for id in cancelled.banners.values() {
            self.backend.close(*id);
        }
        let ids: BTreeSet<_> = identifiers.iter().map(|id| canonical(id)).collect();
        let mut remaining = Vec::with_capacity(self.queued.len());
        let mut released_queued = Vec::new();
        for post in self.queued.drain(..) {
            if ids.contains(post.key.identifier()) {
                completed.push(post.ticket);
                released_queued.push(post.ticket);
            } else {
                remaining.push(post);
            }
        }
        self.queued = remaining;
        for ticket in completed {
            events.push(Event::Completed { ticket, status: LoomNotificationStatus::Cancelled });
        }
        for ticket in released_queued {
            events.push(Event::Released(ticket));
        }
        self.sync_held(&mut events);
        self.push_sync(&mut events);
        events
    }

    fn remove_delivered(&mut self, identifiers: &[&str]) -> Vec<Event> {
        let mut events = Vec::new();
        let update = self.store.remove_delivered(identifiers);
        self.apply_update(update, None, &mut events);
        self.sync_held(&mut events);
        self.push_sync(&mut events);
        events
    }

    fn remove_shown(&mut self) -> Vec<Event> {
        let mut events = Vec::new();
        let update = self.store.remove_all_delivered();
        self.apply_update(update, None, &mut events);
        self.pictures.clear();
        self.sync_held(&mut events);
        self.push_sync(&mut events);
        events
    }

    fn on_server_changed(&mut self, recovered: Option<Vec<String>>) -> Vec<Event> {
        let mut events = Vec::new();
        let unsent_tickets = self.store.server_lost();
        let mut unsent = Vec::with_capacity(unsent_tickets.len());
        for store_ticket in unsent_tickets {
            if let Some(post) = self.sent.remove(&store_ticket) {
                unsent.push(QueuedPost { ticket: post.post_ticket, key: post.key, request: post.request, image: post.image });
            }
        }
        let mut abandoned: Vec<(u64, u64)> = self.sent.drain().map(|(store_ticket, post)| (store_ticket, post.post_ticket)).collect();
        abandoned.sort_unstable_by_key(|&(store_ticket, _)| store_ticket);
        unsent.extend(self.queued.drain(..));
        self.queued = unsent;
        for (_, ticket) in abandoned {
            events.push(Event::Completed { ticket, status: LoomNotificationStatus::Cancelled });
        }
        self.sync_held(&mut events);
        self.post_for_store.clear();
        self.pictures.clear();
        events.push(Event::Connecting);
        if let Some(names) = recovered {
            self.generation += 1;
            let current = self.generation;
            self.server = Server::Connecting { generation: current };
            events.extend(self.on_capabilities(current, Some(names)));
        } else {
            let (current, started) = self.begin_connect();
            if !started {
                events.extend(self.on_capabilities(current, None));
            } else {
                self.push_sync(&mut events);
            }
        }
        events
    }

    fn on_bus_lost(&mut self) -> Vec<Event> {
        let mut events = Vec::new();
        let mut waiting: Vec<u64> = self.sent.drain().map(|(_, post)| post.post_ticket).collect();
        waiting.extend(self.queued.drain(..).map(|post| post.ticket));
        waiting.sort_unstable();
        self.store.server_lost();
        self.post_for_store.clear();
        self.pictures.clear();
        self.held.clear();
        self.server = Server::Unavailable;
        for ticket in waiting {
            events.push(Event::Completed { ticket, status: LoomNotificationStatus::Cancelled });
        }
        events.push(Event::Lost);
        events
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum BusCall {
    Capabilities(u64),
    Inhibited { generation: u64, sound: String, inhibitions_cap: bool },
    Notify(u64),
}

#[derive(Debug, PartialEq, Eq)]
enum LateCapabilities {
    Asked(u64),
    Recovered(Vec<String>),
}

struct DbusBackend {
    connection: Connection,
    pending: bus::Calls<BusCall>,
}

impl DbusBackend {
    fn call<B: serde::Serialize + zbus::zvariant::DynamicType>(
        &mut self,
        interface: &str,
        member: &str,
        reply: Option<BusCall>,
        body: &B,
    ) -> bool {
        let message = Message::method_call(PATH, member)
            .and_then(|call| call.destination(SERVICE))
            .and_then(|call| call.interface(interface))
            .and_then(|call| if reply.is_some() { Ok(call) } else { call.with_flags(Flags::NoReplyExpected) })
            .and_then(|call| call.build(body));
        let Ok(message) = message else { return false };
        match reply {
            Some(call) => self.pending.send(&self.connection, &message, call, bus::STARTUP).is_ok(),
            None => self.connection.send(&message).is_ok(),
        }
    }
}

impl Backend for DbusBackend {
    fn get_capabilities(&mut self, generation: u64) -> bool {
        self.call(SERVICE, "GetCapabilities", Some(BusCall::Capabilities(generation)), &())
    }

    fn get_inhibited(&mut self, generation: u64, sound: String, inhibitions_cap: bool) -> bool {
        let arguments = (SERVICE, "Inhibited");
        self.call("org.freedesktop.DBus.Properties", "Get", Some(BusCall::Inhibited { generation, sound, inhibitions_cap }), &arguments)
    }

    fn notify(&mut self, ticket: u64, replaces: u32, call: &Call) -> bool {
        let entry = super::launcher::identity().unwrap_or_default();
        let hints = call.dbus_hints(&entry, |file| notification_file(file, &entry));
        let actions = call.dbus_actions();
        let arguments = ("Telegram", replaces, "telegram", call.summary.as_str(), call.body.as_str(), actions, hints, -1i32);
        self.call(SERVICE, "Notify", Some(BusCall::Notify(ticket)), &arguments)
    }

    fn close(&mut self, id: u32) {
        self.call(SERVICE, "CloseNotification", None, &(id,));
    }

    fn play_sound(&mut self, sound: &str, default_sound: &str) {
        play_notification_sound(sound, default_sound);
    }

    fn make_picture(&mut self, width: u32, height: u32, rgba: &[u8]) -> Option<Picture> {
        Picture::new(width, height, rgba)
    }

    fn now(&self) -> Instant {
        Instant::now()
    }
}

struct Notifications {
    listener: Listener,
    owner: String,
    alerts: Alerts,
    capabilities: Option<LateCapabilities>,
    center: Center<DbusBackend>,
}

#[derive(Debug, PartialEq, Eq)]
enum Signal {
    Closed(u32),
    Token(u32, String),
    Invoked(u32, String),
    Replied(u32, String),
}

static NOTIFICATIONS: Mutex<Option<Notifications>> = Mutex::new(None);
static CONNECTIONS: AtomicU32 = AtomicU32::new(0);

fn lock() -> MutexGuard<'static, Option<Notifications>> {
    NOTIFICATIONS.lock().unwrap_or_else(PoisonError::into_inner)
}

fn notifications<T>(connection: u32, f: impl FnOnce(&mut Notifications) -> T) -> Option<T> {
    lock().as_mut().filter(|n| n.listener.connection == connection).map(f)
}

fn accepts(text: &str) -> bool {
    text.len() <= TEXT_LIMIT && !text.contains('\0')
}

fn capabilities(message: &Message) -> Option<Vec<String>> {
    let body = message.body();
    if body.data().len() > BODY_LIMIT {
        return None;
    }
    let names: Vec<String> = body.deserialize().ok()?;
    (names.len() <= COUNT_LIMIT && names.iter().all(|name| accepts(name))).then_some(names)
}

fn inhibited(message: &Message) -> Option<bool> {
    bool::try_from(message.body().deserialize::<Value<'_>>().ok()?).ok()
}

fn signal(member: &str, message: &Message) -> Option<Signal> {
    let body = message.body();
    if body.data().len() > BODY_LIMIT {
        return None;
    }
    let text = || body.deserialize::<(u32, String)>().ok().filter(|(_, text)| accepts(text));
    match member {
        "NotificationClosed" => body.deserialize::<(u32, u32)>().ok().map(|(id, _)| Signal::Closed(id)),
        "ActivationToken" => text().map(|(id, token)| Signal::Token(id, token)),
        "ActionInvoked" => text().map(|(id, action)| Signal::Invoked(id, action)),
        "NotificationReplied" => text().map(|(id, reply)| Signal::Replied(id, reply)),
        _ => None,
    }
}

fn is_genuine(kind: Type, sender: &str, owner: &str) -> bool {
    !sender.is_empty() && (sender == owner || kind == Type::Error && sender == BUS)
}

fn owner_changed(owner: &mut String, alerts: &mut Alerts, capabilities: &mut Option<LateCapabilities>, old: &str, new: &str) -> Option<bool> {
    if !bus::apply_owner_change(owner, old, new) {
        return None;
    }
    let lost = !old.is_empty();
    *alerts = Alerts::default();
    if lost {
        *capabilities = None;
    }
    Some(lost)
}

fn finish_call(to: &Listener, call: BusCall, reply: Option<&Message>) {
    let events = match call {
        BusCall::Capabilities(generation) => {
            let names = reply.and_then(capabilities);
            notifications(to.connection, |n| n.center.on_capabilities(generation, names)).unwrap_or_default()
        }
        BusCall::Inhibited { generation, sound, inhibitions_cap } => {
            let value = reply.and_then(inhibited);
            notifications(to.connection, |n| n.center.on_inhibited(generation, sound, inhibitions_cap, value));
            Vec::new()
        }
        BusCall::Notify(ticket) => {
            let shown = reply.and_then(|message| message.body().deserialize::<u32>().ok()).unwrap_or(0);
            notifications(to.connection, |n| {
                if shown != 0 {
                    n.alerts.show(shown);
                }
                n.center.on_notify_reply(ticket, shown)
            })
            .unwrap_or_default()
        }
    };
    to.tell_all(events);
}

fn receive(to: &Listener, message: &Message) {
    let header = message.header();
    let sender = header.sender().map(|name| name.as_str()).unwrap_or_default();
    let kind = message.message_type();
    match kind {
        Type::MethodReturn | Type::Error => {
            let reply = (kind == Type::MethodReturn).then_some(message);
            let answer = header.reply_serial().and_then(|serial| {
                notifications(to.connection, |n| is_genuine(kind, sender, &n.owner).then(|| n.center.backend.pending.take(serial)).flatten())
                    .flatten()
            });
            match answer {
                Some(bus::Answer::OnTime(call)) => finish_call(to, call, reply),
                Some(bus::Answer::Late(BusCall::Capabilities(generation))) => {
                    let Some(names) = reply.and_then(capabilities) else { return };
                    let events = notifications(to.connection, |n| {
                        if n.owner != sender || !matches!(n.capabilities, Some(LateCapabilities::Asked(last)) if last == generation) {
                            return Vec::new();
                        }
                        n.capabilities = Some(LateCapabilities::Recovered(names.clone()));
                        n.center.on_server_changed(Some(names))
                    })
                    .unwrap_or_default();
                    to.tell_all(events);
                }
                _ => {}
            }
        }
        Type::Signal => match (header.interface().map(|name| name.as_str()), header.member().map(|name| name.as_str())) {
            (Some(SERVICE), Some(member)) if notifications(to.connection, |n| is_genuine(kind, sender, &n.owner)) == Some(true) => {
                match signal(member, message) {
                    Some(Signal::Closed(id)) => {
                        let events = notifications(to.connection, |n| {
                            n.alerts.close(id);
                            n.center.on_closed(id)
                        })
                        .unwrap_or_default();
                        to.tell_all(events);
                    }
                    Some(Signal::Token(id, token)) => {
                        notifications(to.connection, |n| n.alerts.offer(id, token));
                    }
                    Some(Signal::Invoked(id, action)) => {
                        let (token, events) = notifications(to.connection, |n| {
                            let token = n.alerts.invoke(id);
                            let events = n.center.on_invoked(id, &action);
                            (token, events)
                        })
                        .unwrap_or_default();
                        if let Some(token) = token {
                            activation::clicked(&token);
                        }
                        to.tell_all(events);
                    }
                    Some(Signal::Replied(id, reply)) => {
                        let events = notifications(to.connection, |n| n.center.on_replied(id, &reply)).unwrap_or_default();
                        to.tell_all(events);
                    }
                    None => {}
                }
            }
            (Some(BUS), Some("NameOwnerChanged")) => {
                if let Some((old, new)) = bus::owner_change(message, SERVICE) {
                    let events = notifications(to.connection, |n| {
                        let lost = owner_changed(&mut n.owner, &mut n.alerts, &mut n.capabilities, &old, &new)?;
                        if lost {
                            let _ = n.center.backend.pending.reset();
                        }
                        let recovered = match n.capabilities.take() {
                            Some(LateCapabilities::Recovered(names)) => Some(names),
                            _ => None,
                        };
                        let events = n.center.on_server_changed(recovered);
                        n.capabilities = Some(LateCapabilities::Asked(n.center.generation));
                        Some(events)
                    })
                    .flatten()
                    .unwrap_or_default();
                    to.tell_all(events);
                }
            }
            _ => {}
        },
        _ => {}
    }
}

fn start<T>(
    slot: &Mutex<Option<T>>,
    entry: T,
    spawn: impl FnOnce(Box<dyn FnOnce() + Send + 'static>) -> io::Result<()>,
    listen: impl FnOnce() + Send + 'static,
) -> io::Result<()> {
    let (ready, gate) = mpsc::sync_channel(1);
    spawn(Box::new(move || {
        if gate.recv().is_ok() {
            listen();
        }
    }))?;
    *slot.lock().unwrap_or_else(PoisonError::into_inner) = Some(entry);
    let _ = ready.send(());
    Ok(())
}

fn connect(connection: Connection, receive: Receive) -> zbus::Result<u32> {
    let _ = pictures::init_folder();
    let (pending, messages) = bus::messages(&connection);
    let bus = DBusProxy::new(&connection)?;
    let rules = [
        format!("type='signal',sender='{SERVICE}',path='{PATH}',interface='{SERVICE}'"),
        bus::owner_rule(SERVICE),
    ];
    for rule in &rules {
        bus.add_match_rule(rule.as_str().try_into()?)?;
    }
    let owner = bus.get_name_owner(SERVICE.try_into()?).map(|name| name.to_string()).unwrap_or_default();
    let to = Listener { connection: CONNECTIONS.fetch_add(1, Ordering::Relaxed) + 1, receive };
    let mut center = Center::new(DbusBackend { connection, pending }, SOUND_PAUSE);
    let (generation, started) = center.begin_connect();
    let entry = Notifications {
        listener: to.clone(),
        owner,
        alerts: Alerts::default(),
        capabilities: Some(LateCapabilities::Asked(generation)),
        center,
    };
    let spawn = |task: Box<dyn FnOnce() + Send + 'static>| {
        thread::Builder::new().name("loom-notifications".into()).spawn(task).map(|_| ())
    };
    let number = to.connection;
    start(&NOTIFICATIONS, entry, spawn, move || {
        if !started {
            let events = notifications(to.connection, |n| n.center.on_capabilities(generation, None)).unwrap_or_default();
            to.tell_all(events);
        }
        messages.listen(
            || notifications(to.connection, |n| n.center.backend.pending.next()),
            |message| self::receive(&to, message),
            |call| self::finish_call(&to, call, None),
        );
        let mut slot = lock();
        let events = slot
            .take_if(|n| n.listener.connection == to.connection)
            .map(|mut n| {
                let _ = n.center.backend.pending.reset();
                n.center.on_bus_lost()
            })
            .unwrap_or_default();
        drop(slot);
        to.tell_all(events);
    })?;
    Ok(number)
}

fn text_slice(bytes: &[u8], range: LoomNotificationRange) -> Option<&str> {
    std::str::from_utf8(bytes.get(range.start..range.end)?).ok()
}

fn decode_post(post: &LoomNotificationPost, text: &[u8], image_rgba: &[u8]) -> Option<PostInput> {
    let identifier = text_slice(text, post.identifier)?.to_owned();
    let title = text_slice(text, post.title)?.to_owned();
    let subtitle = if post.has_subtitle { Some(text_slice(text, post.subtitle)?.to_owned()) } else { None };
    let body = text_slice(text, post.body)?.to_owned();
    let sound = if post.has_sound { Some(text_slice(text, post.sound)?.to_owned()) } else { None };
    let dismiss = if post.has_dismiss { Some(text_slice(text, post.dismiss)?.to_owned()) } else { None };
    let reply = if post.has_reply {
        Some(OwnedReply {
            title: text_slice(text, post.reply_title)?.to_owned(),
            placeholder: text_slice(text, post.reply_placeholder)?.to_owned(),
            submit: text_slice(text, post.reply_submit)?.to_owned(),
        })
    } else {
        None
    };
    let image = pictures::is_valid(post.image_width, post.image_height, image_rgba.len()).then(|| RawImage {
        width: post.image_width,
        height: post.image_height,
        rgba: image_rgba.to_vec(),
    });
    Some(PostInput {
        account: post.has_account.then_some(post.account),
        identifier,
        request: OwnedRequest { title, subtitle, body, sound, dismiss, reply },
        image,
    })
}

fn split_identifiers(bytes: &[u8]) -> Vec<&str> {
    if bytes.is_empty() {
        return Vec::new();
    }
    let trimmed = bytes.strip_suffix(&[0xFF]).unwrap_or(bytes);
    trimmed.split(|&byte| byte == 0xFF).filter_map(|part| std::str::from_utf8(part).ok()).collect()
}

#[ffi_export]
pub fn loom_notifications_connect(receive: extern "C" fn(LoomNotificationEvent)) -> u32 {
    let current = lock().as_ref().map(|n| n.listener.connection);
    let tell = move |connection, event: Event| event.send(connection, receive);
    current.unwrap_or_else(|| bus::session().and_then(|connection| connect(connection, Arc::new(tell))).unwrap_or(0))
}

#[ffi_export]
pub fn loom_notifications_send(
    connection: u32,
    post: &LoomNotificationPost,
    text: c_slice::Ref<'_, u8>,
    image_rgba: c_slice::Ref<'_, u8>,
) -> LoomNotificationSendResult {
    let Some(input) = decode_post(post, &text, &image_rgba) else {
        return LoomNotificationSendResult { ticket: 0, status: LoomNotificationStatus::Rejected };
    };
    let outcome = notifications(connection, |n| {
        let (result, events) = n.center.send(input);
        (result, events, n.listener.clone())
    });
    match outcome {
        Some((result, events, listener)) => {
            listener.tell_all(events);
            result
        }
        None => LoomNotificationSendResult { ticket: 0, status: LoomNotificationStatus::Unavailable },
    }
}

#[ffi_export]
pub fn loom_notifications_remove_pending(connection: u32, identifiers: c_slice::Ref<'_, u8>) {
    let names = split_identifiers(&identifiers);
    if names.is_empty() {
        return;
    }
    let outcome = notifications(connection, |n| (n.center.remove_pending(&names), n.listener.clone()));
    if let Some((events, listener)) = outcome {
        listener.tell_all(events);
    }
}

#[ffi_export]
pub fn loom_notifications_remove_delivered(connection: u32, identifiers: c_slice::Ref<'_, u8>) {
    let names = split_identifiers(&identifiers);
    if names.is_empty() {
        return;
    }
    let outcome = notifications(connection, |n| (n.center.remove_delivered(&names), n.listener.clone()));
    if let Some((events, listener)) = outcome {
        listener.tell_all(events);
    }
}

#[ffi_export]
pub fn loom_notifications_remove_shown(connection: u32) {
    let outcome = notifications(connection, |n| (n.center.remove_shown(), n.listener.clone()));
    if let Some((events, listener)) = outcome {
        listener.tell_all(events);
    }
}
