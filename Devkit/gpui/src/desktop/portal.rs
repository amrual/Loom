use super::{activation, appearance, awake, bus, parent, proxy::linux::Answer};
pub use events::LoomPortalEvent;
use events::{Event, LoomPortalEventKind as Kind, listen, tell};
use safer_ffi::prelude::*;
use std::{
    collections::{BTreeSet, HashMap},
    ffi::OsStr,
    future::Future,
    io,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};
use zbus::{
    blocking::{Connection, fdo::DBusProxy},
    message::{Message, Type},
    zvariant::{DynamicType, ObjectPath, OwnedObjectPath, OwnedValue, Value},
};

mod camera;
mod dialogs;
mod events;
mod handler;
#[cfg(test)]
mod handler_tests;
mod keep;
mod location;
mod network;
mod proxy;
mod screencast;
pub mod settings;
mod workspace;

pub(super) use dialogs::file_path;
#[cfg(test)]
pub(super) use workspace::{loom_portal_open, loom_portal_reveal};

const BUS: &str = "org.freedesktop.DBus";
const NO_REPLY: &str = "org.freedesktop.DBus.Error.NoReply";
const SERVICE: &str = "org.freedesktop.portal.Desktop";
const PATH: &str = "/org/freedesktop/portal/desktop";
const OPEN: &str = "org.freedesktop.portal.OpenURI";
const INHIBIT: &str = "org.freedesktop.portal.Inhibit";
const MEMORY: &str = "org.freedesktop.portal.MemoryMonitor";
const IDLE: u32 = 8;
const KEEP_RETRY: Duration = Duration::from_secs(1);
const MANAGER: &str = "org.freedesktop.FileManager1";
const REQUEST: &str = "org.freedesktop.portal.Request";
const SESSION: &str = "org.freedesktop.portal.Session";
const BODY_LIMIT: usize = 4 << 20;
const HANDLE_LIMIT: usize = 4 << 10;
const URI_LIMIT: usize = 32 << 10;
const COUNT_LIMIT: usize = 4096;

#[derive(Clone)]
enum Reply {
    Dialog(u32),
    Awake(String),
    Appearance(u64),
    LocationCreate(u32),
    LocationStart(u32),
    Camera(u64),
}

enum Timeout {
    Reply(Reply),
    Location(Vec<location::Action>),
}

impl Reply {
    fn client_id(&self) -> Option<u32> {
        match self {
            Self::Dialog(id)
            | Self::LocationCreate(id)
            | Self::LocationStart(id) => Some(*id),
            Self::Awake(_) | Self::Appearance(_) | Self::Camera(_) => None,
        }
    }

    fn is_managed(&self) -> bool {
        matches!(self, Self::Dialog(_) | Self::LocationCreate(_) | Self::LocationStart(_) | Self::Camera(_))
    }

    fn request(&self) -> Option<(&'static str, &str)> {
        match self {
            Self::Awake(token) => Some((REQUEST, token)),
            Self::Dialog(_) | Self::Appearance(_) | Self::LocationCreate(_) | Self::LocationStart(_) | Self::Camera(_) => None,
        }
    }

    fn late_interface(&self) -> Option<&'static str> {
        match self {
            Self::Dialog(_) | Self::Camera(_) => Some(REQUEST),
            Self::LocationCreate(_) => Some(SESSION),
            Self::LocationStart(_) => None,
            other => other.request().map(|(interface, _)| interface),
        }
    }

    fn timeout(self) {
        match self {
            Self::Dialog(id) => {
                if let Some(actions) = portal(|p| p.dialogs.on_timeout(id)) {
                    run_dialogs(actions);
                }
            }
            Self::LocationCreate(id) => {
                if let Some(actions) = portal(|p| p.location.timeout_create(id)) {
                    run_location(actions);
                }
            }
            Self::LocationStart(id) => {
                if let Some(actions) = portal(|p| p.location.timeout_start(id)) {
                    run_location(actions);
                }
            }
            Self::Camera(call) => {
                if let Some(actions) = portal(|p| p.camera.timeout(call)) {
                    run_camera(actions);
                }
            }
            other => {
                if let Some((interface, token)) = other.request()
                    && let Some(handle) = expected(interface, token)
                {
                    close(&handle, interface);
                }
                other.fail();
            }
        }
    }

    fn fail(self) {
        match self {
            Self::Awake(_) | Self::Appearance(_) => self.finish(None),
            Self::Dialog(_) | Self::LocationCreate(_) | Self::LocationStart(_) | Self::Camera(_) => {}
        }
    }

    fn finish(self, message: Option<&Message>) {
        match self {
            Self::Dialog(id) => {
                let (code, path) = handle(message);
                let actual = (code == 1).then_some(path);
                let missing = code == 0;
                if let Some(actions) = portal(|p| p.dialogs.on_reply(id, actual, missing)) {
                    run_dialogs(actions);
                }
            }
            Self::Awake(token) => {
                let (code, handle) = match handle(message) {
                    (0 | 1, handle) => awake::hold(handle),
                    refused => refused,
                };
                kept(&token, (code == 1).then_some(handle));
            }
            Self::Appearance(generation) => {
                let reply = message.filter(|message| message.message_type() == Type::MethodReturn);
                if let Some(reply) = reply {
                    super::window::follow_primary_paste(settings::primary_paste(reply));
                }
                let snapshot = reply.and_then(settings::read_snapshot);
                if settings::apply_portal(generation, snapshot) {
                    appearance::refresh();
                }
            }
            Self::LocationCreate(id) => {
                let (code, path) = handle(message);
                let session = (code == 1).then_some(path);
                let actions = portal(|p| {
                    let name = p.connection.unique_name().map(|name| name.as_str()).unwrap_or_default().to_owned();
                    p.location.create_replied(id, session, &name, Instant::now())
                });
                if let Some(actions) = actions {
                    run_location(actions);
                }
            }
            Self::LocationStart(id) => {
                let (code, path) = handle(message);
                let actual = (code == 1).then_some(path);
                if let Some(actions) = portal(|p| p.location.start_replied(id, actual)) {
                    run_location(actions);
                }
            }
            Self::Camera(call) => {
                let (code, path) = handle(message);
                let actual = (code == 1).then_some(path);
                if let Some(actions) = portal(|p| p.camera.replied(call, actual)) {
                    run_camera(actions);
                }
            }
        }
    }
}

fn expected(interface: &str, token: &str) -> Option<String> {
    if token.is_empty() {
        return None;
    }
    let sender = portal(|p| p.connection.unique_name().cloned()).flatten()?;
    let sender = sender.as_str().trim_start_matches(':').replace('.', "_");
    let folder = if interface == SESSION { "session" } else { "request" };
    Some(format!("{PATH}/{folder}/{sender}/{token}"))
}

fn handle(message: Option<&Message>) -> (u32, String) {
    let Some(message) = message else { return (0, String::new()) };
    if message.message_type() == Type::Error {
        let header = message.header();
        let name = header.error_name().map(|name| name.as_str()).unwrap_or_default();
        let absent = header.sender().is_some_and(|sender| sender.as_str() == BUS) && name != NO_REPLY;
        return (if absent || proxy::MISSING.contains(&name) { 0 } else { 2 }, String::new());
    }
    let body = message.body();
    let path = (body.data().len() <= HANDLE_LIMIT).then(|| body.deserialize::<OwnedObjectPath>().ok()).flatten();
    path.map_or((2, String::new()), |path| (1, path.to_string()))
}

struct Portal {
    connection: Connection,
    owner: String,
    network_signals: bool,
    pending: bus::Calls<Reply>,
    asked: BTreeSet<u32>,
    location: location::Manager,
    dialogs: dialogs::Manager,
    camera: camera::Manager,
}

static PORTAL: Mutex<Option<Portal>> = Mutex::new(None);
static SERVED: AtomicBool = AtomicBool::new(false);

pub(super) fn served() -> bool {
    SERVED.load(Ordering::Relaxed)
}

fn lock() -> MutexGuard<'static, Option<Portal>> {
    PORTAL.lock().unwrap_or_else(PoisonError::into_inner)
}

fn portal<T>(f: impl FnOnce(&mut Portal) -> T) -> Option<T> {
    lock().as_mut().map(f)
}

fn is_genuine(kind: Type, sender: &str, owner: &str) -> bool {
    !sender.is_empty() && (sender == owner || kind == Type::Error && sender == BUS)
}

fn genuine(message: &Message) -> bool {
    let header = message.header();
    let sender = header.sender().map(|name| name.as_str()).unwrap_or_default();
    portal(|p| is_genuine(message.message_type(), sender, &p.owner)) == Some(true)
}

fn owner_changed(owner: &mut String, old: &str, new: &str) -> Option<bool> {
    if old != owner.as_str() || old == new {
        return None;
    }
    owner.clear();
    owner.push_str(new);
    Some(!old.is_empty())
}

fn network_changed() {
    if portal(|p| p.network_signals) == Some(true) {
        network::changed();
    }
}

static KEEPS: Mutex<keep::Keeps> = Mutex::new(keep::Keeps::new());

fn keeps<T>(f: impl FnOnce(&mut keep::Keeps) -> T) -> T {
    f(&mut KEEPS.lock().unwrap_or_else(PoisonError::into_inner))
}

fn ask_to_keep(ask: keep::Ask) {
    if portal(|_| ()).is_none() {
        return kept(&ask.token, None);
    }
    let options = HashMap::from([("handle_token", Value::from(ask.token.as_str())), ("reason", Value::from(ask.reason.as_str()))]);
    request(Reply::Awake(ask.token.clone()), INHIBIT, "Inhibit", &(parent::or_window(""), IDLE, options));
}

fn kept(token: &str, handle: Option<String>) {
    match keeps(|keeps| keeps.replied(token, handle)) {
        keep::Next::Nothing => {}
        keep::Next::Close(handle) => let_go(&handle),
        keep::Next::Retry(token) => {
            let _ = thread::Builder::new().name("loom-awake".into()).spawn(move || {
                thread::sleep(KEEP_RETRY);
                if let Some(ask) = keeps(|keeps| keeps.retry(&token)) {
                    ask_to_keep(ask);
                }
            });
        }
    }
}

fn receive(message: &Message) {
    let header = message.header();
    let sender = header.sender().map(|name| name.as_str()).unwrap_or_default();
    let path = header.path().map(|path| path.as_str()).filter(|path| path.len() <= HANDLE_LIMIT).unwrap_or_default();
    let genuine = genuine(message);
    let about = |kind, handle: &str| Event { text: Some(handle.to_owned()), ..Event::new(kind) };
    match message.message_type() {
        Type::MethodReturn | Type::Error if genuine => {
            match header.reply_serial().and_then(|serial| portal(|p| p.pending.take(serial)).flatten()) {
                Some(bus::Answer::OnTime(reply)) => reply.finish(Some(message)),
                Some(bus::Answer::Late(reply)) if message.message_type() == Type::MethodReturn => {
                    let (code, handle) = handle(Some(message));
                    if code == 1
                        && let Some(interface) = reply.late_interface()
                    {
                        close(&handle, interface);
                    }
                }
                _ => {}
            }
        }
        Type::Signal => match (header.interface().map(|name| name.as_str()), header.member().map(|name| name.as_str())) {
            (Some(REQUEST), Some("Response")) if genuine => {
                let body = message.body();
                let parsed = (body.data().len() <= BODY_LIMIT)
                    .then(|| body.deserialize::<(u32, HashMap<String, OwnedValue>)>().ok())
                    .flatten();
                let code = parsed.as_ref().map_or(u32::MAX, |(code, _)| *code);
                if let Some(actions) = portal(|p| p.location.on_response(path, code, Instant::now())).flatten() {
                    run_location(actions);
                    return;
                }
                let dialog_results = parsed.as_ref().map(|(_, results)| results);
                if let Some(actions) = portal(|p| p.dialogs.on_response(path, code, dialog_results)).flatten() {
                    run_dialogs(actions);
                    return;
                }
                if let Some(actions) = portal(|p| p.camera.on_response(path, code)).flatten() {
                    run_camera(actions);
                    return;
                }
                tell(Event { code, ..about(Kind::Answered, path) });
            }
            (Some(SESSION), Some("Closed")) if genuine => {
                if let Some(actions) = portal(|p| p.location.on_session_closed(path)).flatten() {
                    run_location(actions);
                } else {
                    tell(about(Kind::Closed, path));
                }
            }
            (Some(location::INTERFACE), Some("LocationUpdated")) if genuine && path == PATH => {
                if let Some((session, place)) = location::update(message)
                    && let Some(actions) = portal(|p| p.location.on_location(&session, place, location::now_unix()))
                {
                    run_location(actions);
                }
            }
            (Some(settings::INTERFACE), Some("SettingChanged")) if genuine && path == PATH => {
                if settings::changed(message) {
                    refresh_appearance();
                }
            }
            (Some(MEMORY), Some("LowMemoryWarning")) if genuine && path == PATH => {
                if let Ok(level) = message.body().deserialize::<u8>() {
                    super::memory::warned(level);
                }
            }
            (Some(network::INTERFACE), Some("changed")) if genuine && path == PATH && message.body().is_empty() => {
                network_changed();
            }
            (Some(BUS), Some("NameOwnerChanged")) if sender == BUS => {
                let Ok((name, old, new)) = message.body().deserialize::<(String, String, String)>() else {
                    return;
                };
                if name == SERVICE {
                    let Some((lost, replies, asked, location_actions, dialog_actions, camera_actions)) = portal(|p| {
                        let lost = owner_changed(&mut p.owner, &old, &new)?;
                        Some(if lost {
                            (
                                true,
                                p.pending.reset(),
                                std::mem::take(&mut p.asked),
                                p.location.service_lost(),
                                p.dialogs.service_lost(),
                                p.camera.service_lost(),
                            )
                        } else {
                            Default::default()
                        })
                    }).flatten() else {
                        return;
                    };
                    if lost {
                        awake::release_all();
                        asked.into_iter().map(Event::failure).for_each(tell);
                        tell(Event::new(Kind::Restarted));
                        keeps(keep::Keeps::lost).into_iter().for_each(ask_to_keep);
                        replies.into_iter().filter(|reply| !matches!(reply, Reply::Appearance(_))).for_each(Reply::fail);
                        run_location(location_actions);
                        run_dialogs(dialog_actions);
                        run_camera(camera_actions);
                    }
                    if !new.is_empty() {
                        refresh_appearance();
                    }
                    network_changed();
                }
            }
            _ => {}
        },
        _ => {}
    }
}

fn refresh_appearance() {
    let generation = settings::next_generation();
    request(Reply::Appearance(generation), settings::INTERFACE, "ReadAll", &([settings::NAMESPACE, settings::GNOME].as_slice(),));
}

fn start<T>(
    slot: &Mutex<Option<T>>,
    entry: T,
    connected: impl FnOnce(),
    spawn: impl FnOnce(Box<dyn FnOnce() + Send + 'static>) -> io::Result<()>,
    follow: impl FnOnce() + Send + 'static,
) -> io::Result<()> {
    let (ready, gate) = mpsc::sync_channel(1);
    spawn(Box::new(move || {
        if gate.recv().is_ok() {
            follow();
        }
    }))?;
    *slot.lock().unwrap_or_else(PoisonError::into_inner) = Some(entry);
    connected();
    let _ = ready.send(());
    Ok(())
}

fn connect(connection: Connection) -> zbus::Result<()> {
    let (pending, messages) = bus::messages(&connection);
    let bus = DBusProxy::new(&connection)?;
    let rules = [
        format!("type='signal',sender='{SERVICE}',interface='{REQUEST}',member='Response'"),
        format!("type='signal',sender='{SERVICE}',interface='{SESSION}',member='Closed'"),
        format!("type='signal',sender='{SERVICE}',path='{PATH}',interface='{}',member='LocationUpdated'", location::INTERFACE),
        format!(
            "type='signal',sender='{SERVICE}',path='{PATH}',interface='{}',member='SettingChanged',arg0='{}'",
            settings::INTERFACE,
            settings::NAMESPACE
        ),
        format!(
            "type='signal',sender='{SERVICE}',path='{PATH}',interface='{}',member='SettingChanged',arg0='{}'",
            settings::INTERFACE,
            settings::GNOME
        ),
        format!("type='signal',sender='{SERVICE}',path='{PATH}',interface='{MEMORY}',member='LowMemoryWarning'"),
        format!("type='signal',sender='{BUS}',interface='{BUS}',member='NameOwnerChanged',arg0='{SERVICE}'"),
    ];
    for rule in &rules {
        bus.add_match_rule(rule.as_str().try_into()?)?;
    }
    let rule = format!("type='signal',sender='{SERVICE}',path='{PATH}',interface='{}',member='changed'", network::INTERFACE);
    let network_signals = rule.as_str().try_into().is_ok_and(|rule| bus.add_match_rule(rule).is_ok());
    let owner = bus.get_name_owner(SERVICE.try_into()?).map(|name| name.to_string()).unwrap_or_default();
    let name = connection.unique_name().map(|name| name.to_string()).unwrap_or_default();
    let entry = Portal {
        connection,
        owner,
        network_signals,
        pending,
        asked: BTreeSet::new(),
        location: location::Manager::default(),
        dialogs: dialogs::Manager::default(),
        camera: camera::Manager::default(),
    };
    let connected = || tell(Event { text: Some(name), ..Event::new(Kind::Connected) });
    let spawn = |task: Box<dyn FnOnce() + Send + 'static>| {
        thread::Builder::new().name("loom-portal".into()).spawn(task).map(|_| ())
    };
    start(&PORTAL, entry, connected, spawn, move || {
        messages.listen(
            || {
                portal(|p| {
                    let now = Instant::now();
                    let expired = p.location.expire(now);
                    if !expired.is_empty() {
                        return bus::Next::Expired(Timeout::Location(expired));
                    }
                    let location_wait = p.location.next_deadline().map(|deadline| deadline.saturating_duration_since(now));
                    match p.pending.next() {
                        bus::Next::Expired(reply) => bus::Next::Expired(Timeout::Reply(reply)),
                        bus::Next::Wait(wait) => bus::Next::Wait(location_wait.map_or(wait, |left| wait.min(left))),
                    }
                })
            },
            receive,
            |timeout| match timeout {
                Timeout::Reply(reply) => reply.timeout(),
                Timeout::Location(actions) => run_location(actions),
            },
        );
        network_changed();
        lose();
    })?;
    refresh_appearance();
    SERVED.store(true, Ordering::Relaxed);
    Ok(())
}

fn lose() {
    let Some(mut p) = lock().take() else { return };
    p.asked.into_iter().map(Event::failure).for_each(tell);
    awake::release_all();
    keeps(keep::Keeps::disconnected);
    tell(Event::new(Kind::Lost));
    p.pending.reset().into_iter().filter(|reply| !reply.is_managed()).filter_map(|reply| reply.client_id()).map(Event::failure).for_each(tell);
    run_location(p.location.service_lost());
    run_dialogs(p.dialogs.connection_lost());
    run_camera(p.camera.service_lost());
    if settings::clear_portal() {
        appearance::refresh();
    }
}

static CONNECT: Mutex<()> = Mutex::new(());

#[ffi_export]
pub fn loom_portal_connect(event: extern "C" fn(LoomPortalEvent)) -> bool {
    let _connecting = CONNECT.lock().unwrap_or_else(PoisonError::into_inner);
    if lock().is_some() {
        return true;
    }
    listen(Arc::new(move |told| told.send(event)));
    bus::session().and_then(connect).is_ok()
}

fn open(member: &str, target: impl serde::Serialize + zbus::zvariant::Type, direct: Option<&OsStr>) -> bool {
    let token = activation::token();
    let fallback = || direct.is_some_and(|direct| handler::open(direct, token.as_deref()));
    let Some(connection) = portal(|p| p.connection.clone()) else { return fallback() };
    let options: HashMap<&str, Value> = token.iter().map(|token| ("activation_token", Value::from(token.as_str()))).collect();
    match connection.call_method(Some(SERVICE), PATH, Some(OPEN), member, &(parent::or_window(""), target, options)) {
        Ok(reply) => reply.body().deserialize::<OwnedObjectPath>().is_ok(),
        Err(error) => handler::is_missing(&error) && fallback(),
    }
}

fn send_location(reply: Reply, member: &str, body: &(impl serde::Serialize + DynamicType)) {
    let failed = portal(|p| {
        let message = Message::method_call(PATH, member)
            .and_then(|call| call.destination(SERVICE))
            .and_then(|call| call.interface(location::INTERFACE))
            .and_then(|call| call.build(body));
        let Ok(message) = message else { return Some(reply) };
        p.pending.send(&p.connection, &message, reply, location::TIMEOUT).err()
    });
    if let Some(Some(reply)) = failed {
        reply.finish(None);
    }
}

fn run_location(actions: Vec<location::Action>) {
    for action in actions {
        match action {
            location::Action::CreateSession { id, token, accuracy } => {
                let options = HashMap::from([("session_handle_token", Value::from(token.as_str())), ("accuracy", Value::from(accuracy))]);
                send_location(Reply::LocationCreate(id), "CreateSession", &(options,));
            }
            location::Action::Start { id, session, token } => {
                let Ok(session) = ObjectPath::try_from(session.as_str()) else {
                    if let Some(follow) = portal(|p| p.location.start_replied(id, None)) {
                        run_location(follow);
                    }
                    continue;
                };
                let options = HashMap::from([("handle_token", Value::from(token.as_str()))]);
                send_location(Reply::LocationStart(id), "Start", &(session, parent::or_window(""), options));
            }
            location::Action::CloseSession(session) => close(&session, SESSION),
            location::Action::Finish(outcome) => tell(outcome.into_event()),
        }
    }
}

fn run_dialogs(actions: Vec<dialogs::Action>) {
    for action in actions {
        match action {
            dialogs::Action::Call { id, token, spec } => {
                let options = spec.portal_options(&token);
                request(Reply::Dialog(id), dialogs::INTERFACE, spec.member(), &(parent::or_window(&spec.parent), spec.title.as_str(), &options));
            }
            dialogs::Action::CloseRequest(handle) => close(&handle, REQUEST),
            dialogs::Action::RunFallback { id, spec, handle, folders } => {
                dialogs::run_fallback(id, spec, handle, folders, move |outcome| {
                    if let Some(follow) = portal(|p| p.dialogs.on_fallback_finished(id, outcome)) {
                        run_dialogs(follow);
                    }
                });
            }
            dialogs::Action::CancelFallback(handle) => handle.cancel(),
            dialogs::Action::Finish(outcome) => tell(outcome.into_event()),
        }
    }
}

fn run_camera(actions: Vec<camera::Action>) {
    for action in actions {
        match action {
            camera::Action::AccessCamera { call, token } => {
                let options = HashMap::from([("handle_token", Value::from(token.as_str()))]);
                request(Reply::Camera(call), camera::INTERFACE, "AccessCamera", &(options,));
            }
            camera::Action::CloseRequest(handle) => close(&handle, REQUEST),
            camera::Action::Finish(outcome) => tell(outcome.into_event()),
        }
    }
}

fn request(reply: Reply, interface: &str, member: &str, body: &(impl serde::Serialize + DynamicType)) {
    let id = reply.client_id();
    let failed = portal(|p| {
        let message = Message::method_call(PATH, member)
            .and_then(|call| call.destination(SERVICE))
            .and_then(|call| call.interface(interface))
            .and_then(|call| call.build(body));
        let Ok(message) = message else { return Some(reply) };
        let timeout = if p.owner.is_empty() { bus::STARTUP } else { bus::PATIENCE };
        p.pending.send(&p.connection, &message, reply, timeout).err()
    });
    match failed {
        Some(Some(reply)) => reply.finish(None),
        Some(None) => {}
        None => {
            if let Some(id) = id {
                tell(Event::failure(id));
            }
        }
    }
}

fn ask<F: Future<Output = Event> + Send + 'static>(id: u32, name: &'static str, question: impl FnOnce(zbus::Connection) -> F) {
    let asked = portal(|p| {
        p.asked.insert(id);
        p.connection.inner().clone()
    });
    let Some(connection) = asked else { return tell(Event::failure(id)) };
    let executor = connection.executor().clone();
    let answer = question(connection);
    executor.spawn(async move {
        let event = answer.await;
        if portal(|p| p.asked.remove(&id)) == Some(true) {
            tell(event);
        }
    }, name).detach();
}

#[ffi_export]
pub fn loom_portal_network(id: u32) {
    network::watch(id);
}

#[ffi_export]
pub fn loom_portal_screencast(id: u32) {
    ask(id, "loom screencast source types", move |connection| async move {
        screencast::source_types(connection).await.map_or(Event::failure(id), |value| Event { value, ..Event::answer(id) })
    });
}

pub(super) fn proxies(uri: &str) -> Answer {
    let Some(connection) = portal(|p| p.connection.clone()) else {
        return if served() { Answer::Failed } else { Answer::Missing };
    };
    let message = match connection.call_method(Some(SERVICE), PATH, Some(proxy::INTERFACE), "Lookup", &(uri,)) {
        Ok(message) | Err(zbus::Error::MethodError(_, _, message)) => Some(message),
        Err(_) => None,
    };
    proxy::outcome(message.as_ref().filter(|message| genuine(message)))
}

#[ffi_export]
#[allow(clippy::too_many_arguments)]
pub fn loom_portal_dialog(
    id: u32,
    save: bool,
    modal: bool,
    multiple: bool,
    directory: bool,
    parent: char_p::Ref<'_>,
    title: char_p::Ref<'_>,
    button: char_p::Ref<'_>,
    folder: char_p::Ref<'_>,
    name: char_p::Ref<'_>,
    filters: char_p::Ref<'_>,
) {
    let spec = dialogs::Spec::from_ffi(
        save,
        modal,
        multiple,
        directory,
        parent.to_str(),
        title.to_str(),
        button.to_str(),
        folder.to_str(),
        name.to_str(),
        filters.to_str(),
    );
    let actions = portal(|p| {
        let unique_name = p.connection.unique_name().map(|name| name.as_str()).unwrap_or_default().to_owned();
        p.dialogs.start(id, spec, &unique_name)
    });
    match actions {
        Some(actions) => run_dialogs(actions),
        None => tell(Event::failure(id)),
    }
}

#[ffi_export]
pub fn loom_portal_location(id: u32, accuracy: u32) {
    let actions = portal(|p| p.location.start(id, accuracy, Instant::now()));
    match actions {
        Some(actions) => run_location(actions),
        None => tell(Event::failure(id)),
    }
}

#[ffi_export]
pub fn loom_portal_cancel(id: u32) {
    network::stop(id);
    if let Some((location_actions, dialog_actions)) = portal(|p| (p.location.cancel(id), p.dialogs.cancel(id))) {
        run_location(location_actions);
        run_dialogs(dialog_actions);
    }
}

#[ffi_export]
pub fn loom_portal_inhibit(token: char_p::Ref<'_>, reason: char_p::Ref<'_>) {
    ask_to_keep(keeps(|keeps| keeps.request(token.to_str(), reason.to_str())));
}

#[cfg(feature = "pipewire-camera")]
pub(super) fn camera_remote() -> Option<std::os::fd::OwnedFd> {
    let (connection, owner) = portal(|p| (p.connection.clone(), p.owner.clone()))?;
    if owner.is_empty() { return None; }
    let options = HashMap::<&str, Value<'_>>::new();
    let reply = connection.call_method(Some(owner.as_str()), PATH, Some(camera::INTERFACE), "OpenPipeWireRemote", &(options,)).ok()?;
    reply.body().deserialize::<zbus::zvariant::OwnedFd>().ok().map(Into::into)
}

#[ffi_export]
pub fn loom_portal_access_camera(id: u32) {
    let actions = portal(|p| {
        let name = p.connection.unique_name().map(|name| name.as_str()).unwrap_or_default().to_owned();
        p.camera.start(id, &name)
    });
    match actions {
        Some(actions) => run_camera(actions),
        None => tell(Event::failure(id)),
    }
}

fn close(handle: &str, interface: &str) {
    portal(|p| bus::tell(&p.connection, SERVICE, handle, interface, "Close"));
}

#[ffi_export]
pub fn loom_portal_close(handle: char_p::Ref<'_>) {
    match keeps(|keeps| keeps.release(handle.to_str())) {
        Some(held) => held.iter().for_each(|held| let_go(held)),
        None => let_go(handle.to_str()),
    }
}

fn let_go(handle: &str) {
    awake::release(handle);
    let is_session = handle.strip_prefix(PATH).is_some_and(|rest| rest.starts_with("/session/"));
    close(handle, if is_session { SESSION } else { REQUEST });
}

#[cfg(test)]
mod tests {
    use super::{
        super::{
            appearance::LoomAppearance,
            proxy::{
                address::{Endpoint, Route},
                linux,
            },
        },
        *,
    };
    use zbus::fdo::RequestNameFlags;

    fn results(uris: &[&str]) -> HashMap<String, OwnedValue> {
        let uris: Vec<String> = uris.iter().map(|uri| uri.to_string()).collect();
        HashMap::from([("uris".into(), OwnedValue::try_from(Value::from(uris)).unwrap())])
    }

    #[test]
    fn chosen_files_keep_their_order() {
        assert_eq!(
            dialogs::parse_response(1, 0, Some(&results(&["file:///b", "FILE:///a%20b"])), true, false),
            dialogs::Outcome::Chosen { id: 1, paths: vec!["/b".into(), "/a b".into()] }
        );
    }

    #[test]
    fn dismissal_ignores_the_results() {
        assert_eq!(dialogs::parse_response(1, 1, Some(&results(&["file:///a"])), false, false), dialogs::Outcome::Cancelled(1));
        assert_eq!(dialogs::parse_response(2, 2, None, false, false), dialogs::Outcome::Cancelled(2));
    }

    #[test]
    fn invalid_results_fail() {
        assert_eq!(dialogs::parse_response(1, 0, Some(&HashMap::new()), false, false), dialogs::Outcome::Failed(1));
        assert_eq!(dialogs::parse_response(1, 0, Some(&results(&[])), false, false), dialogs::Outcome::Failed(1));
        assert_eq!(dialogs::parse_response(1, 0, Some(&results(&["file:///a", "https://example.com"])), true, false), dialogs::Outcome::Failed(1));
        assert_eq!(dialogs::parse_response(1, 0, Some(&results(&["file:///a\n"])), false, false), dialogs::Outcome::Failed(1));
        assert_eq!(dialogs::parse_response(1, 0, Some(&results(&["é"])), false, false), dialogs::Outcome::Failed(1));
        assert_eq!(dialogs::parse_response(1, 0, Some(&results(&[&format!("file:///{}", "a".repeat(URI_LIMIT))])), false, false), dialogs::Outcome::Failed(1));
        assert_eq!(dialogs::parse_response(1, 0, Some(&results(&vec!["file:///a"; COUNT_LIMIT + 1])), true, false), dialogs::Outcome::Failed(1));
        let text = HashMap::from([("uris".into(), OwnedValue::try_from(Value::from("file:///a")).unwrap())]);
        assert_eq!(dialogs::parse_response(1, 0, Some(&text), false, false), dialogs::Outcome::Failed(1));
    }

    #[test]
    fn only_the_service_and_bus_errors_are_genuine() {
        for kind in [Type::MethodReturn, Type::Error, Type::Signal] {
            assert!(is_genuine(kind, ":1.7", ":1.7"));
            assert!(!is_genuine(kind, ":1.8", ":1.7"));
            assert!(!is_genuine(kind, "", ""));
            assert_eq!(is_genuine(kind, BUS, ":1.7"), kind == Type::Error);
        }
    }

    static TURN: Mutex<()> = Mutex::new(());

    struct Desktop {
        _turn: MutexGuard<'static, ()>,
        daemon: bus::testing::Running,
        address: String,
        service: Connection,
        calls: mpsc::Receiver<Message>,
        events: mpsc::Receiver<Event>,
        looks: mpsc::Receiver<LoomAppearance>,
    }

    static LOOKS: Mutex<Option<mpsc::Sender<LoomAppearance>>> = Mutex::new(None);

    extern "C" fn look(now: LoomAppearance, _: bool, _: bool) {
        LOOKS.lock().unwrap().as_ref().unwrap().send(now).unwrap();
    }

    impl Desktop {
        fn new() -> Self {
            let turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
            settings::reset_for_test();
            network::reset_for_test();
            *KEEPS.lock().unwrap_or_else(PoisonError::into_inner) = keep::Keeps::new();
            let (daemon, address) = bus::testing::daemon();
            let service = bus::testing::client(&address);
            service.request_name(SERVICE).unwrap();
            let messages = zbus::blocking::MessageIterator::from(&service);
            let (incoming, calls) = mpsc::channel();
            thread::spawn(move || {
                for message in messages.map_while(Result::ok) {
                    if message.message_type() == Type::MethodCall && incoming.send(message).is_err() {
                        break;
                    }
                }
            });
            let (told, events) = mpsc::channel();
            listen(Arc::new(move |event| _ = told.send(event)));
            let (seen, looks) = mpsc::channel();
            *LOOKS.lock().unwrap() = Some(seen);
            appearance::listen(look);
            connect(bus::testing::client(&address)).unwrap();
            portal(|p| p.dialogs.set_fallback_folders(Some(Vec::new())));
            let desktop = Self { _turn: turn, daemon, address, service, calls, events, looks };
            assert_eq!(desktop.event().kind, Kind::Connected);
            let initial = desktop.call("ReadAll");
            desktop.answer(&initial, &HashMap::<&str, HashMap<&str, Value>>::new());
            desktop
        }

        fn call(&self, member: &str) -> Message {
            let call = self.calls.recv_timeout(bus::PATIENCE).unwrap();
            assert_eq!(call.header().member().unwrap().as_str(), member);
            call
        }

        fn event(&self) -> Event {
            self.events.recv_timeout(bus::PATIENCE * 2).unwrap()
        }

        fn has_contrast(&self) -> bool {
            let told = self.looks.recv_timeout(bus::PATIENCE * 2).unwrap();
            assert_eq!(told, appearance::current());
            told.reduced_transparency
        }

        fn answer(&self, call: &Message, body: &(impl serde::Serialize + DynamicType)) {
            self.service.reply(&call.header(), body).unwrap();
        }

        fn accept(&self, call: &Message, path: &str) {
            self.answer(call, &ObjectPath::try_from(path).unwrap());
        }

        fn signal(&self, path: &str, interface: &str, member: &str, body: &(impl serde::Serialize + DynamicType)) {
            self.service.emit_signal(None::<&str>, path, interface, member, body).unwrap();
        }

        fn open(&self, id: u32) -> (Message, String) {
            loom_portal_dialog(
                id,
                false,
                true,
                false,
                false,
                c"".into(),
                c"Attach".into(),
                c"".into(),
                c"".into(),
                c"".into(),
                c"".into(),
            );
            let call = self.call("OpenFile");
            let (_, _, options): (String, String, HashMap<String, OwnedValue>) = call.body().deserialize().unwrap();
            let token = String::try_from(options.get("handle_token").unwrap().try_clone().unwrap()).unwrap();
            let expected_handle = self.expected(&token).unwrap();
            (call, expected_handle)
        }

        fn change_contrast(&self, high: u32) {
            self.signal(PATH, settings::INTERFACE, "SettingChanged", &(settings::NAMESPACE, "contrast", Value::from(high)));
            let settings = HashMap::from([(settings::NAMESPACE, HashMap::from([("contrast", Value::from(high))]))]);
            self.answer(&self.call("ReadAll"), &settings);
        }

        fn expected(&self, token: &str) -> Option<String> {
            Some(expected(REQUEST, token).unwrap())
        }
    }

    impl Drop for Desktop {
        fn drop(&mut self) {
            let _ = self.daemon.0.kill();
            while lock().is_some() {
                thread::yield_now();
            }
        }
    }

    #[test]
    fn a_silent_portal_fails_only_the_unanswered_request() {
        let desktop = Desktop::new();
        let (file, expected_handle) = desktop.open(1);
        loom_portal_access_camera(2);
        desktop.accept(&desktop.call("AccessCamera"), "/camera");
        desktop.signal("/camera", REQUEST, "Response", &(1u32, HashMap::<&str, Value>::new()));
        assert_eq!(desktop.event(), Event { code: camera::CODE_DENIED, ..Event::answer(2) });
        assert_eq!(desktop.event(), Event::failure(1));
        assert_eq!(desktop.call("Close").header().path().unwrap().as_str(), expected_handle);
        desktop.accept(&file, "/request");
        assert_eq!(desktop.call("Close").header().path().unwrap().as_str(), "/request");
        loom_portal_access_camera(3);
        desktop.accept(&desktop.call("AccessCamera"), "/again");
        desktop.signal("/again", REQUEST, "Response", &(0u32, HashMap::<&str, Value>::new()));
        assert_eq!(desktop.event(), Event { code: camera::CODE_GRANTED, ..Event::answer(3) });
    }

    #[test]
    fn a_refused_dialog_ends_and_only_a_missing_portal_falls_back() {
        let desktop = Desktop::new();
        let folder = crate::desktop::test_folder::TestFolder::new();
        folder.write("zenity", "#!/bin/sh\necho '/tmp/from-fallback.txt'\n");
        std::fs::set_permissions(folder.path("zenity"), std::os::unix::fs::PermissionsExt::from_mode(0o700)).unwrap();
        let dir = std::path::Path::new(&folder.path("zenity")).parent().unwrap().to_path_buf();
        portal(|p| p.dialogs.set_fallback_folders(Some(vec![dir])));

        let refuse = |call: &Message, name: &str| desktop.service.reply_error(&call.header(), name, &("no",)).unwrap();
        let (one, _) = desktop.open(1);
        refuse(&one, "org.freedesktop.DBus.Error.UnknownMethod");
        assert_eq!(desktop.event(), Event { items: Some(vec!["/tmp/from-fallback.txt".into()]), ..Event::answer(1) });
        let (two, _) = desktop.open(2);
        refuse(&two, "org.freedesktop.portal.Error.NotAllowed");
        assert_eq!(desktop.event(), Event::failure(2));
        loom_portal_location(3, 3);
        refuse(&desktop.call("CreateSession"), "org.freedesktop.portal.Error.NotAllowed");
        assert_eq!(desktop.event(), Event { code: location::CODE_DISABLED, ..Event::answer(3) });
        loom_portal_access_camera(4);
        refuse(&desktop.call("AccessCamera"), "org.freedesktop.portal.Error.NotAllowed");
        assert_eq!(desktop.event(), Event::failure(4));
    }

    #[test]
    fn a_restart_fails_what_waits_and_keeps_the_contrast() {
        let desktop = Desktop::new();
        desktop.change_contrast(1);
        assert!(desktop.has_contrast());
        let _ = desktop.open(2);
        let question = thread::spawn(|| proxies("https://example.org/"));
        let lookup = desktop.call("Lookup");
        loom_portal_screencast(5);
        desktop.call("Get");
        desktop.service.release_name(SERVICE).unwrap();
        assert_eq!(desktop.event(), Event::failure(5));
        assert_eq!(desktop.event(), Event::new(Kind::Restarted));
        assert_eq!(desktop.event(), Event::failure(2));
        assert!(appearance::current().reduced_transparency);
        desktop.answer(&lookup, &["direct://"].as_slice());
        assert_eq!(question.join().unwrap(), Answer::Failed);
        desktop.service.request_name(SERVICE).unwrap();
        let settings = HashMap::from([(settings::NAMESPACE, HashMap::from([("contrast", Value::from(1u32))]))]);
        desktop.answer(&desktop.call("ReadAll"), &settings);
        assert!(appearance::current().reduced_transparency);
        let question = thread::spawn(|| proxies("https://example.org/"));
        desktop.answer(&desktop.call("Lookup"), &["direct://"].as_slice());
        assert_eq!(question.join().unwrap(), Answer::Proxies(vec!["direct://".into()]));
    }

    #[test]
    fn the_proxy_follows_a_portal_that_answers_refuses_is_missing_or_stays_silent() {
        let desktop = Desktop::new();
        let asked = |answer: &dyn Fn(&Message)| {
            let variable = |name: &str| (name == "https_proxy").then(|| "socks5://from-the-environment".to_owned());
            let question = thread::spawn(move || linux::route("https://name:word@example.org/path", proxies, variable));
            let call = desktop.call("Lookup");
            assert_eq!(call.body().deserialize::<String>().unwrap(), "https://example.org/");
            answer(&call);
            question.join().unwrap()
        };
        let refused = |name: &'static str| {
            let desktop = &desktop;
            move |call: &Message| desktop.service.reply_error(&call.header(), name, &("no",)).unwrap()
        };
        let proxy = |host: &str, port| Route::Socks(Endpoint { host: host.into(), port });
        assert_eq!(asked(&|call| desktop.answer(call, &["http://other:8080", "socks5://proxy:9050", "direct://"].as_slice())), proxy("proxy", 9050));
        assert_eq!(asked(&|call| desktop.answer(call, &["direct://"].as_slice())), Route::Direct);
        assert_eq!(asked(&refused("org.freedesktop.portal.Error.NotAllowed")), Route::Unavailable);
        assert_eq!(asked(&refused("org.freedesktop.DBus.Error.UnknownMethod")), proxy("from-the-environment", 1080));
        let start = Instant::now();
        assert_eq!(asked(&|_| {}), Route::Unavailable);
        assert!(start.elapsed() >= bus::PATIENCE);
    }

    #[test]
    fn a_question_about_the_proxy_that_hangs_does_not_hold_the_next_one() {
        let desktop = Desktop::new();
        let first = thread::spawn(|| proxies("https://first.example/"));
        let hanging = desktop.call("Lookup");
        let second = thread::spawn(|| proxies("https://second.example/"));
        desktop.answer(&desktop.call("Lookup"), &["direct://"].as_slice());
        assert_eq!(second.join().unwrap(), Answer::Proxies(vec!["direct://".into()]));
        assert!(!first.is_finished());
        desktop.answer(&hanging, &["socks5://proxy"].as_slice());
        assert_eq!(first.join().unwrap(), Answer::Proxies(vec!["socks5://proxy".into()]));
    }

    #[test]
    fn a_lost_connection_answers_every_request_once() {
        let mut desktop = Desktop::new();
        desktop.change_contrast(1);
        assert!(desktop.has_contrast());
        let _ = desktop.open(2);
        let question = thread::spawn(|| proxies("https://example.org/"));
        desktop.call("Lookup");
        loom_portal_screencast(5);
        desktop.call("Get");
        desktop.daemon.0.kill().unwrap();
        let (waiting, rest): (Vec<_>, Vec<_>) = (0..3).map(|_| desktop.event()).partition(|event| event.id > 2);
        let kinds = [Kind::Lost, Kind::Replied];
        assert_eq!(waiting, [Event::failure(5)]);
        assert_eq!(question.join().unwrap(), Answer::Failed);
        assert_eq!(proxies("https://example.org/"), Answer::Failed);
        assert_eq!(rest.iter().map(|event| event.kind).collect::<Vec<_>>(), kinds);
        assert_eq!(rest[1], Event::failure(2));
        assert!(!desktop.has_contrast());
        loom_portal_dialog(
            7,
            false,
            true,
            false,
            false,
            c"".into(),
            c"".into(),
            c"".into(),
            c"".into(),
            c"".into(),
            c"".into(),
        );
        loom_portal_network(8);
        assert_eq!(desktop.event(), Event::failure(7));
        assert_eq!(desktop.event(), Event { id: 8, code: u32::MAX, ..Event::new(Kind::NetworkChanged) });
        assert!(desktop.events.try_recv().is_err());
    }

    #[test]
    fn an_application_holds_the_display_through_the_portal() {
        let desktop = Desktop::new();
        desktop.service.request_name_with_flags(SERVICE, RequestNameFlags::AllowReplacement.into()).unwrap();
        loom_portal_inhibit(c"video".into(), c"Video Playing".into());
        let call = desktop.call("Inhibit");
        desktop.accept(&call, &expected(REQUEST, "video").unwrap());
        let next = bus::testing::client(&desktop.address);
        let calls = zbus::blocking::MessageIterator::from(&next);
        next.request_name_with_flags(SERVICE, RequestNameFlags::ReplaceExisting.into()).unwrap();
        assert_eq!(desktop.event(), Event::new(Kind::Restarted));
        let mut calls = calls.map_while(Result::ok).filter(|message| message.message_type() == Type::MethodCall);
        let again = calls.find(|call| call.header().member().is_some_and(|member| member.as_str() == "Inhibit")).unwrap();
        let (_, flags, options): (String, u32, HashMap<String, OwnedValue>) = again.body().deserialize().unwrap();
        let text = |name: &str| String::try_from(options[name].try_clone().unwrap()).unwrap();
        assert_eq!((flags, text("reason")), (IDLE, "Video Playing".into()));
        let handle = expected(REQUEST, &text("handle_token")).unwrap();
        next.reply(&again.header(), &ObjectPath::try_from(handle.as_str()).unwrap()).unwrap();
        loom_portal_access_camera(99);
        let asked = calls.find(|call| call.header().member().is_some_and(|member| member.as_str() == "AccessCamera")).unwrap();
        next.reply(&asked.header(), &ObjectPath::try_from("/after").unwrap()).unwrap();
        next.emit_signal(None::<&str>, "/after", REQUEST, "Response", &(0u32, HashMap::<&str, Value>::new())).unwrap();
        assert_eq!(desktop.event(), Event { code: camera::CODE_GRANTED, ..Event::answer(99) });
        loom_portal_close(c"video".into());
        let close = calls.find(|call| call.header().member().is_some_and(|member| member.as_str() == "Close")).unwrap();
        assert_eq!(close.header().path().unwrap().as_str(), handle);
    }

    #[test]
    fn contrast_is_told_when_it_changes_and_before_the_answer() {
        let desktop = Desktop::new();
        for (high, changed) in [(0, false), (1, true), (1, false), (0, true)] {
            desktop.change_contrast(high);
            if changed {
                assert_eq!(desktop.has_contrast(), high == 1);
            }
        }
        desktop.change_contrast(1);
        assert!(desktop.has_contrast());
        desktop.signal(PATH, settings::INTERFACE, "SettingChanged", &(settings::NAMESPACE, "contrast", Value::from(0u32)));
        desktop.service.reply_error(&desktop.call("ReadAll").header(), "org.freedesktop.DBus.Error.Failed", &("no",)).unwrap();
        assert!(!desktop.has_contrast());
        desktop.change_contrast(1);
        assert!(desktop.has_contrast());
        desktop.signal(PATH, settings::INTERFACE, "SettingChanged", &(settings::NAMESPACE, "contrast", Value::from(0u32)));
        desktop.call("ReadAll");
        desktop.service.release_name(SERVICE).unwrap();
        assert_eq!(desktop.event(), Event::new(Kind::Restarted));
        assert!(appearance::current().reduced_transparency);
    }

    #[test]
    fn an_event_carries_everything_the_portal_sent() {
        let desktop = Desktop::new();
        let about = |kind, text: &str| Event { text: Some(text.into()), ..Event::new(kind) };

        loom_portal_dialog(
            1,
            false,
            true,
            true,
            false,
            c"".into(),
            c"".into(),
            c"".into(),
            c"".into(),
            c"".into(),
            c"".into(),
        );
        let call = desktop.call("OpenFile");
        desktop.accept(&call, "/request/dialog");
        let uris = vec!["file:///b", "file:///a"];
        desktop.signal("/request/dialog", REQUEST, "Response", &(0u32, HashMap::from([("uris", Value::from(uris))])));
        assert_eq!(desktop.event(), Event { items: Some(vec!["/b".into(), "/a".into()]), ..Event::answer(1) });

        desktop.signal("/request/1", REQUEST, "Response", &(0u32, HashMap::<&str, Value>::new()));
        assert_eq!(desktop.event(), about(Kind::Answered, "/request/1"));
        desktop.signal("/session/1", SESSION, "Closed", &());
        assert_eq!(desktop.event(), about(Kind::Closed, "/session/1"));
    }

    #[test]
    fn a_warning_about_memory_goes_to_the_memory_service() {
        static HEARD: Mutex<Vec<u32>> = Mutex::new(Vec::new());
        extern "C" fn told(level: u32) {
            HEARD.lock().unwrap().push(level);
        }
        let desktop = Desktop::new();
        super::super::memory::loom_memory_observe(told);
        desktop.signal(PATH, MEMORY, "LowMemoryWarning", &255u8);
        desktop.signal("/session/1", SESSION, "Closed", &());
        desktop.event();
        super::super::memory::loom_memory_stop();
        assert!(HEARD.lock().unwrap().contains(&2));
    }

    #[test]
    fn sessions_and_requests_are_closed_by_their_own_interface() {
        let desktop = Desktop::new();
        for (path, interface) in [("/org/freedesktop/portal/desktop/session/1_2/a", SESSION), ("/org/freedesktop/portal/desktop/request/1_2/session", REQUEST)] {
            loom_portal_close(char_p::new(path).as_ref());
            let call = desktop.call("Close");
            assert_eq!((call.header().path().unwrap().as_str(), call.header().interface().unwrap().as_str()), (path, interface));
        }
    }

    #[test]
    fn a_dialog_arrives_with_all_its_options() {
        let desktop = Desktop::new();
        loom_portal_dialog(
            1,
            false,
            true,
            true,
            false,
            c"x11:1".into(),
            "Файл\0".try_into().unwrap(),
            c"Use_it".into(),
            "file:///tmp/Папка\0".try_into().unwrap(),
            c"".into(),
            c"e:txt\ne:md".into(),
        );
        let call = desktop.call("OpenFile");
        let body = call.body();
        let (parent, title, options): (&str, &str, HashMap<&str, Value>) = body.deserialize().unwrap();
        let token = options.get("handle_token").unwrap().downcast_ref::<&str>().unwrap();
        let filters: Vec<dialogs::PortalFilter> = vec![(
            "*.txt, *.md".into(),
            vec![(0, "*.[tT][xX][tT]".into()), (0, "*.[mM][dD]".into())],
        )];
        assert_eq!((parent, title), ("x11:1", "Файл"));
        assert_eq!(
            options,
            HashMap::from([
                ("handle_token", Value::from(token)),
                ("modal", Value::from(true)),
                ("multiple", Value::from(true)),
                ("directory", Value::from(false)),
                ("accept_label", Value::from("Use__it")),
                ("current_folder", Value::from("/tmp/Папка\0".as_bytes())),
                ("filters", Value::from(filters)),
            ])
        );
    }

    #[test]
    fn a_refusal_differs_from_a_missing_service() {
        let call = Message::method_call(PATH, "OpenFile").unwrap().build(&()).unwrap();
        let error = |sender: &str, name: &str| {
            let error = Message::error(&call.header(), name).unwrap().sender(sender).unwrap().build(&("no",)).unwrap();
            handle(Some(&error)).0
        };
        for name in ["ServiceUnknown", "Spawn.ChildExited", "TimedOut", "AccessDenied"] {
            assert_eq!(error(BUS, &format!("org.freedesktop.DBus.Error.{name}")), 0, "{name}");
        }
        for name in ["UnknownObject", "UnknownInterface", "UnknownMethod"] {
            assert_eq!(error(":1.7", &format!("org.freedesktop.DBus.Error.{name}")), 0, "{name}");
        }
        assert_eq!(error(BUS, NO_REPLY), 2);
        for name in ["org.freedesktop.portal.Error.NotAllowed", "org.freedesktop.portal.Error.InvalidArgument", "org.freedesktop.DBus.Error.AccessDenied"] {
            assert_eq!(error(":1.7", name), 2, "{name}");
        }
        assert_eq!(handle(None).0, 0);
        let answer = || Message::method_return(&call.header()).unwrap();
        let path = ObjectPath::try_from("/request/1").unwrap();
        assert_eq!(handle(Some(&answer().build(&(path,)).unwrap())), (1, "/request/1".into()));
        assert_eq!(handle(Some(&answer().build(&(7u32,)).unwrap())).0, 2);
    }

    #[test]
    fn filters_have_the_portal_signature() {
        let filters: Vec<dialogs::PortalFilter> = vec![("*.txt".into(), vec![(0, "*.txt".into())])];
        assert_eq!(Value::from(filters).value_signature().to_string(), "a(sa(us))");
    }

    #[test]
    fn a_failed_reader_leaves_no_connection_and_tells_nothing() {
        let slot = Mutex::new(None);
        let refuse = |_: Box<dyn FnOnce() + Send>| Err(io::Error::new(io::ErrorKind::WouldBlock, "spawn failed"));
        assert!(start(&slot, (), || panic!("connected"), refuse, || panic!("read")).is_err());
        assert!(slot.lock().unwrap().is_none());
    }

    #[test]
    fn the_connection_is_told_before_the_reader_starts() {
        let (order, told) = mpsc::channel();
        let reader = order.clone();
        let connected = move || {
            thread::sleep(std::time::Duration::from_millis(20));
            order.send("connected").unwrap();
        };
        let spawn = |task| {
            thread::spawn(task);
            Ok(())
        };
        let slot = Mutex::new(None);
        assert!(start(&slot, (), connected, spawn, move || reader.send("read").unwrap()).is_ok());
        assert!(slot.lock().unwrap().is_some());
        assert_eq!(told.iter().collect::<Vec<_>>(), ["connected", "read"]);
    }

    #[test]
    fn stale_loss_owner_change_is_ignored() {
        let mut owner = ":1.9".to_owned();
        assert_eq!(owner_changed(&mut owner, ":1.5", ""), None);
        assert_eq!(owner, ":1.9");
    }

    #[test]
    fn stale_replace_owner_change_is_ignored() {
        let mut owner = ":1.9".to_owned();
        assert_eq!(owner_changed(&mut owner, ":1.5", ":1.7"), None);
        assert_eq!(owner, ":1.9");
        assert_eq!(owner_changed(&mut owner, ":1.5", ":1.9"), None);
        assert_eq!(owner, ":1.9");
    }

    #[test]
    fn stale_activation_owner_change_is_ignored() {
        let mut owner = ":1.9".to_owned();
        assert_eq!(owner_changed(&mut owner, "", ":1.5"), None);
        assert_eq!(owner, ":1.9");
        assert_eq!(owner_changed(&mut owner, "", ":1.9"), None);
        assert_eq!(owner, ":1.9");
    }

    #[test]
    fn duplicate_owner_change_is_ignored() {
        let mut owner = ":1.9".to_owned();
        assert_eq!(owner_changed(&mut owner, ":1.9", ":1.9"), None);
        assert_eq!(owner, ":1.9");
        let mut empty = String::new();
        assert_eq!(owner_changed(&mut empty, "", ""), None);
        assert_eq!(empty, "");
    }

    #[test]
    fn genuine_activation_updates_owner_without_loss() {
        let mut owner = String::new();
        assert_eq!(owner_changed(&mut owner, "", ":1.9"), Some(false));
        assert_eq!(owner, ":1.9");
    }

    #[test]
    fn genuine_replace_updates_owner() {
        let mut owner = ":1.9".to_owned();
        assert_eq!(owner_changed(&mut owner, ":1.9", ":1.12"), Some(true));
        assert_eq!(owner, ":1.12");
    }

    #[test]
    fn genuine_loss_clears_owner() {
        let mut owner = ":1.9".to_owned();
        assert_eq!(owner_changed(&mut owner, ":1.9", ""), Some(true));
        assert_eq!(owner, "");
    }

    #[test]
    fn connect_returns_true_when_already_connected() {
        extern "C" fn ignored(_: LoomPortalEvent) {}
        let _desktop = Desktop::new();
        assert!(loom_portal_connect(ignored));
    }

    #[test]
    fn a_portal_that_was_there_once_stays_the_way_to_the_camera_after_its_loss() {
        drop(Desktop::new());
        assert!(lock().is_none() && served());
    }

    #[test]
    fn pending_session_inhibit_and_camera_replies_fail_on_disconnect() {
        let mut desktop = Desktop::new();
        loom_portal_location(10, 3);
        desktop.call("CreateSession");
        loom_portal_location(11, 4);
        let create = desktop.call("CreateSession");
        desktop.accept(&create, "/org/freedesktop/portal/desktop/session/1_1/loc");
        desktop.call("Start");
        loom_portal_inhibit(c"idle".into(), c"Video".into());
        desktop.call("Inhibit");
        loom_portal_access_camera(13);
        desktop.call("AccessCamera");

        desktop.daemon.0.kill().unwrap();
        let mut failed_ids = Vec::new();
        let mut saw_lost = false;
        while failed_ids.len() < 3 || !saw_lost {
            let event = desktop.event();
            match event.kind {
                Kind::Replied => {
                    assert_eq!(event, Event::failure(event.id));
                    failed_ids.push(event.id);
                }
                Kind::Lost => saw_lost = true,
                _ => {}
            }
        }
        failed_ids.sort_unstable();
        assert!(saw_lost);
        assert_eq!(failed_ids, [10, 11, 13]);
        assert!(lock().is_none());

        loom_portal_location(20, 3);
        loom_portal_inhibit(c"after".into(), c"Video".into());
        loom_portal_access_camera(22);
        for id in [20, 22] {
            assert_eq!(desktop.event(), Event::failure(id));
        }
        assert!(desktop.events.try_recv().is_err());
    }

    #[test]
    fn location_request_completes_through_dbus_and_closes_session() {
        let desktop = Desktop::new();
        loom_portal_location(1, 4);
        let create = desktop.call("CreateSession");
        let (options,): (HashMap<String, OwnedValue>,) = create.body().deserialize().unwrap();
        assert_eq!(u32::try_from(options.get("accuracy").unwrap().try_clone().unwrap()).unwrap(), 4);
        let session = "/org/freedesktop/portal/desktop/session/1_1/loc";
        desktop.accept(&create, session);
        let start = desktop.call("Start");
        let (got_session, _, start_options): (OwnedObjectPath, String, HashMap<String, OwnedValue>) = start.body().deserialize().unwrap();
        assert_eq!(got_session.as_str(), session);
        let token = String::try_from(start_options.get("handle_token").unwrap().try_clone().unwrap()).unwrap();
        let expected_handle = desktop.expected(&token).unwrap();
        desktop.accept(&start, &expected_handle);
        desktop.signal(&expected_handle, REQUEST, "Response", &(0u32, HashMap::<&str, Value>::new()));
        let place = HashMap::from([
            ("Latitude", Value::from(50.45)),
            ("Longitude", Value::from(30.52)),
            ("Accuracy", Value::from(25.0)),
            ("Altitude", Value::from(120.0)),
            ("Speed", Value::from(1.5)),
            ("Heading", Value::from(90.0)),
            ("Timestamp", Value::from((1_000u64, 500_000u64))),
        ]);
        desktop.signal(PATH, location::INTERFACE, "LocationUpdated", &(ObjectPath::try_from(session).unwrap(), place));
        let event = desktop.event();
        assert_eq!((event.kind, event.id, event.code), (Kind::Replied, 1, location::CODE_OK));
        let close_call = desktop.call("Close");
        assert_eq!((close_call.header().path().unwrap().as_str(), close_call.header().interface().unwrap().as_str()), (session, SESSION));
        assert!(desktop.events.try_recv().is_err());
    }

    #[test]
    fn location_cancel_closes_open_and_late_sessions() {
        let desktop = Desktop::new();
        loom_portal_location(1, 3);
        let create = desktop.call("CreateSession");
        loom_portal_cancel(1);
        let late = "/org/freedesktop/portal/desktop/session/1_1/late";
        desktop.accept(&create, late);
        let close_call = desktop.call("Close");
        assert_eq!((close_call.header().path().unwrap().as_str(), close_call.header().interface().unwrap().as_str()), (late, SESSION));
        assert!(desktop.events.try_recv().is_err());

        loom_portal_location(2, 3);
        let create = desktop.call("CreateSession");
        let open = "/org/freedesktop/portal/desktop/session/1_1/open";
        desktop.accept(&create, open);
        desktop.call("Start");
        loom_portal_cancel(2);
        let close_call = desktop.call("Close");
        assert_eq!((close_call.header().path().unwrap().as_str(), close_call.header().interface().unwrap().as_str()), (open, SESSION));
        assert!(desktop.events.try_recv().is_err());
    }

    #[test]
    fn dialog_cancel_closes_open_and_late_requests() {
        let desktop = Desktop::new();
        let (call, _) = desktop.open(1);
        loom_portal_cancel(1);
        let late = "/org/freedesktop/portal/desktop/request/1_1/late";
        desktop.accept(&call, late);
        let close_call = desktop.call("Close");
        assert_eq!((close_call.header().path().unwrap().as_str(), close_call.header().interface().unwrap().as_str()), (late, REQUEST));
        assert!(desktop.events.try_recv().is_err());

        let (call, _) = desktop.open(2);
        let open = "/org/freedesktop/portal/desktop/request/1_1/open";
        desktop.accept(&call, open);
        loom_portal_cancel(2);
        let close_call = desktop.call("Close");
        assert_eq!((close_call.header().path().unwrap().as_str(), close_call.header().interface().unwrap().as_str()), (open, REQUEST));
        assert!(desktop.events.try_recv().is_err());
    }

    #[test]
    fn open_and_reveal_talk_to_the_desktop_portal_and_file_manager() {
        let desktop = Desktop::new();
        let folder = crate::desktop::test_folder::TestFolder::new();
        folder.write("Отчёт #1%.txt", "one");
        folder.write("Отчёт #1%.txt.bak", "two");
        let first_str = folder.path("Отчёт #1%.txt");
        let second_str = folder.path("Отчёт #1%.txt.bak");

        let handle = thread::spawn(|| loom_portal_open(c"https://example.org/a%20b?q=1#c".into()));
        let uri_call = desktop.call("OpenURI");
        let (_, uri, _): (String, String, HashMap<String, OwnedValue>) = uri_call.body().deserialize().unwrap();
        assert_eq!(uri, "https://example.org/a%20b?q=1#c");
        desktop.accept(&uri_call, "/request/uri");
        assert!(handle.join().unwrap());

        let file_arg = first_str.clone();
        let handle = thread::spawn(move || loom_portal_open(char_p::new(file_arg).as_ref()));
        let file_call = desktop.call("OpenFile");
        desktop.accept(&file_call, "/request/file");
        assert!(handle.join().unwrap());

        let batch = format!("{first_str}\n{second_str}");
        loom_portal_reveal(char_p::new(batch.as_str()).as_ref());
        let dir_call = desktop.call("OpenDirectory");
        desktop.accept(&dir_call, "/request/dir");

        desktop.service.request_name(MANAGER).unwrap();
        loom_portal_reveal(char_p::new(batch.as_str()).as_ref());
        let show = desktop.call("ShowItems");
        let (shown, _): (Vec<String>, String) = show.body().deserialize().unwrap();
        desktop.answer(&show, &());
        assert_eq!(shown.len(), 2);
        assert!(shown[0].contains("%D0%9E%D1%82%D1%87%D1%91%D1%82%20%231%25.txt"));
        assert!(shown[1].ends_with(".bak"));
    }

    #[test]
    fn camera_request_coalesces_and_handles_switched_handle_through_dbus() {
        let desktop = Desktop::new();
        loom_portal_access_camera(1);
        loom_portal_access_camera(2);
        let call = desktop.call("AccessCamera");
        desktop.accept(&call, "/other/camera");
        desktop.signal("/other/camera", REQUEST, "Response", &(0u32, HashMap::<&str, Value>::new()));
        assert_eq!(desktop.event(), Event { code: camera::CODE_GRANTED, ..Event::answer(1) });
        assert_eq!(desktop.event(), Event { code: camera::CODE_GRANTED, ..Event::answer(2) });
        loom_portal_access_camera(3);
        assert_eq!(desktop.event(), Event { code: camera::CODE_GRANTED, ..Event::answer(3) });
        assert!(desktop.calls.try_recv().is_err());
        assert!(desktop.events.try_recv().is_err());
    }
}
