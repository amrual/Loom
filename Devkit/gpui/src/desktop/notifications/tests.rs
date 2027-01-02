use super::*;
use crate::desktop::test_folder::TestFolder;
use std::{
    collections::BTreeMap,
    fs,
    os::unix::fs::{PermissionsExt, symlink},
    path::{Path, PathBuf},
};

static ONE_BUS: Mutex<()> = Mutex::new(());

fn disconnect(daemon: bus::testing::Running) {
    drop(daemon);
    let deadline = Instant::now() + bus::PATIENCE;
    while lock().is_some() && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(5));
    }
    assert!(lock().is_none());
}

fn ignored() -> Receive {
    Arc::new(|_, _| {})
}

fn told() -> (Receive, mpsc::Receiver<(u32, Event)>) {
    let (send, events) = mpsc::channel();
    (Arc::new(move |connection, event| _ = send.send((connection, event))), events)
}

fn server(address: &str) -> (Connection, mpsc::Receiver<Message>) {
    let service = bus::testing::client(address);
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
    (service, calls)
}

fn next(calls: &mpsc::Receiver<Message>, member: &str) -> Message {
    let message = calls.recv_timeout(bus::PATIENCE).unwrap();
    assert_eq!(message.header().member().unwrap(), member);
    message
}

fn pack_post(
    account: Option<i64>,
    identifier: &str,
    title: &str,
    subtitle: Option<&str>,
    body: &str,
    sound: Option<&str>,
    dismiss: Option<&str>,
    reply: Option<(&str, &str, &str)>,
) -> (LoomNotificationPost, Vec<u8>) {
    let mut text = Vec::new();
    let mut add = |value: &str| {
        let start = text.len();
        text.extend_from_slice(value.as_bytes());
        LoomNotificationRange { start, end: text.len() }
    };
    let identifier = add(identifier);
    let title = add(title);
    let (has_subtitle, subtitle) = match subtitle {
        Some(value) => (true, add(value)),
        None => (false, LoomNotificationRange::default()),
    };
    let body = add(body);
    let (has_sound, sound) = match sound {
        Some(value) => (true, add(value)),
        None => (false, LoomNotificationRange::default()),
    };
    let (has_dismiss, dismiss) = match dismiss {
        Some(value) => (true, add(value)),
        None => (false, LoomNotificationRange::default()),
    };
    let (has_reply, reply_title, reply_placeholder, reply_submit) = match reply {
        Some((r_title, r_placeholder, r_submit)) => (true, add(r_title), add(r_placeholder), add(r_submit)),
        None => (false, LoomNotificationRange::default(), LoomNotificationRange::default(), LoomNotificationRange::default()),
    };
    let post = LoomNotificationPost {
        has_account: account.is_some(),
        account: account.unwrap_or(0),
        identifier,
        title,
        subtitle,
        body,
        sound,
        dismiss,
        reply_title,
        reply_placeholder,
        reply_submit,
        has_subtitle,
        has_sound,
        has_dismiss,
        has_reply,
        image_width: 0,
        image_height: 0,
    };
    (post, text)
}

fn encode_ids(ids: &[&str]) -> Vec<u8> {
    let mut bytes = Vec::new();
    for id in ids {
        bytes.extend_from_slice(id.as_bytes());
        bytes.push(0xFF);
    }
    bytes
}

fn show(connection: u32, identifier: &str) -> LoomNotificationSendResult {
    let (post, text) = pack_post(None, identifier, "One", None, "", None, None, None);
    loom_notifications_send(connection, &post, text.as_slice().into(), [].as_slice().into())
}

fn wait_for(events: &mpsc::Receiver<(u32, Event)>, wanted: impl Fn(&Event) -> bool) -> Event {
    let deadline = Instant::now() + bus::PATIENCE * 2;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        assert!(!left.is_zero(), "timed out waiting for event");
        let (_, event) = events.recv_timeout(left).unwrap();
        if wanted(&event) {
            return event;
        }
    }
}

extern "C" fn unheard(_: LoomNotificationEvent) {}

#[test]
fn initial_capabilities_answer_makes_the_connection_ready() {
    let _one = ONE_BUS.lock().unwrap();
    let (daemon, address) = bus::testing::daemon();
    let (service, calls) = server(&address);
    let (receive, events) = told();
    let connection = connect(bus::testing::client(&address), receive).unwrap();
    let caps = next(&calls, "GetCapabilities");
    service.reply(&caps.header(), &vec!["actions", "body"]).unwrap();
    assert_eq!(wait_for(&events, |event| matches!(event, Event::Ready)), Event::Ready);
    let sent = show(connection, "m1");
    assert_eq!(sent.status, LoomNotificationStatus::Ok);
    assert_eq!(sent.ticket, 1);
    let notify = next(&calls, "Notify");
    service.reply(&notify.header(), &7u32).unwrap();
    assert_eq!(wait_for(&events, |event| matches!(event, Event::Delivered(1))), Event::Delivered(1));
    assert_eq!(wait_for(&events, |event| matches!(event, Event::Completed { ticket: 1, status: LoomNotificationStatus::Ok })), Event::Completed { ticket: 1, status: LoomNotificationStatus::Ok });
    disconnect(daemon);
}

#[test]
fn malformed_capabilities_marks_the_server_unavailable() {
    let _one = ONE_BUS.lock().unwrap();
    let (daemon, address) = bus::testing::daemon();
    let (service, calls) = server(&address);
    let (receive, events) = told();
    let connection = connect(bus::testing::client(&address), receive).unwrap();
    let caps = next(&calls, "GetCapabilities");
    service.reply(&caps.header(), &7u32).unwrap();
    assert_eq!(wait_for(&events, |event| matches!(event, Event::Unavailable)), Event::Unavailable);
    assert_eq!(show(connection, "m1").status, LoomNotificationStatus::Unavailable);
    disconnect(daemon);
}

#[test]
fn a_lost_connection_refuses_what_waits_and_then_a_handler_connects_again() {
    let _one = ONE_BUS.lock().unwrap();
    let (daemon, address) = bus::testing::daemon();
    let (next_daemon, next_address) = bus::testing::daemon();
    let (service, calls) = server(&address);
    let (next_service, next_calls) = server(&next_address);
    let (send, events) = mpsc::channel();
    let (again, reconnected) = mpsc::channel();
    let (receive, next_events) = told();
    let connection = connect(
        bus::testing::client(&address),
        Arc::new(move |connection, event: Event| {
            if event == Event::Lost {
                assert!(lock().is_none());
                assert_eq!(show(connection, "late").status, LoomNotificationStatus::Unavailable);
                let newer = connect(bus::testing::client(&next_address), receive.clone()).unwrap();
                assert_eq!(show(connection, "late").status, LoomNotificationStatus::Unavailable);
                again.send(newer).unwrap();
            }
            send.send((connection, event)).unwrap();
        }),
    )
    .unwrap();
    service.reply(&next(&calls, "GetCapabilities").header(), &vec!["actions", "body"]).unwrap();
    assert_eq!(wait_for(&events, |event| matches!(event, Event::Ready)), Event::Ready);
    assert_eq!(show(connection, "a").ticket, 1);
    assert_eq!(show(connection, "b").ticket, 2);
    next(&calls, "Notify");
    next(&calls, "Notify");
    drop(daemon);
    let newer = reconnected.recv_timeout(bus::PATIENCE * 2).unwrap();
    assert_eq!(wait_for(&events, |event| matches!(event, Event::Completed { ticket: 1, status: LoomNotificationStatus::Cancelled })), Event::Completed { ticket: 1, status: LoomNotificationStatus::Cancelled });
    assert_eq!(wait_for(&events, |event| matches!(event, Event::Completed { ticket: 2, status: LoomNotificationStatus::Cancelled })), Event::Completed { ticket: 2, status: LoomNotificationStatus::Cancelled });
    assert_eq!(wait_for(&events, |event| matches!(event, Event::Lost)), Event::Lost);
    assert_ne!(newer, connection);
    next_service.reply(&next(&next_calls, "GetCapabilities").header(), &vec!["actions"]).unwrap();
    assert_eq!(wait_for(&next_events, |event| matches!(event, Event::Ready)), Event::Ready);
    assert_eq!(loom_notifications_connect(unheard), newer);
    disconnect(next_daemon);
}

#[test]
fn only_the_current_connection_reaches_the_server() {
    let _one = ONE_BUS.lock().unwrap();
    let (first_daemon, address) = bus::testing::daemon();
    let old = connect(bus::testing::client(&address), ignored()).unwrap();
    disconnect(first_daemon);
    assert_eq!(show(old, "m1").status, LoomNotificationStatus::Unavailable);
    loom_notifications_remove_shown(old);

    let (daemon, address) = bus::testing::daemon();
    let (service, calls) = server(&address);
    let (receive, events) = told();
    let connection = connect(bus::testing::client(&address), receive).unwrap();
    service.reply(&next(&calls, "GetCapabilities").header(), &vec!["actions", "body"]).unwrap();
    assert_eq!(wait_for(&events, |event| matches!(event, Event::Ready)), Event::Ready);

    assert_eq!(show(old, "m1").status, LoomNotificationStatus::Unavailable);
    assert_eq!(show(0, "m1").status, LoomNotificationStatus::Unavailable);
    assert_eq!(show(connection, "m1").ticket, 1);
    let notify = next(&calls, "Notify");
    service.reply(&notify.header(), &7u32).unwrap();
    wait_for(&events, |event| matches!(event, Event::Delivered(1)));
    loom_notifications_remove_delivered(old, encode_ids(&["m1"]).as_slice().into());
    loom_notifications_remove_delivered(connection, encode_ids(&["m1"]).as_slice().into());
    assert_eq!(next(&calls, "CloseNotification").body().deserialize::<u32>().unwrap(), 7);
    assert!(calls.try_recv().is_err());
    disconnect(daemon);
}

#[test]
fn a_new_connection_waits_for_a_call_in_flight() {
    let _one = ONE_BUS.lock().unwrap();
    let (daemon, address) = bus::testing::daemon();
    let client = bus::testing::client(&address);
    let (send, connected) = mpsc::channel();
    let in_flight = lock();
    thread::spawn(move || send.send(connect(client, ignored()).unwrap()));
    assert_eq!(connected.recv_timeout(Duration::from_millis(150)), Err(mpsc::RecvTimeoutError::Timeout));
    drop(in_flight);
    let connection = connected.recv_timeout(bus::PATIENCE).unwrap();
    assert_ne!(connection, 0);
    disconnect(daemon);
}

#[test]
fn a_handler_may_ask_again_inside_an_answer() {
    let _one = ONE_BUS.lock().unwrap();
    let (daemon, address) = bus::testing::daemon();
    let (service, calls) = server(&address);
    let (send, events) = mpsc::channel();
    let connection = connect(
        bus::testing::client(&address),
        Arc::new(move |connection, event: Event| {
            if event == Event::Ready {
                assert_eq!(loom_notifications_connect(unheard), connection);
                assert_eq!(show(connection, "from-ready").ticket, 1);
            } else if event == Event::Delivered(1) {
                loom_notifications_remove_delivered(connection, encode_ids(&["from-ready"]).as_slice().into());
            }
            send.send(event).unwrap();
        }),
    )
    .unwrap();
    service.reply(&next(&calls, "GetCapabilities").header(), &vec!["body"]).unwrap();
    let notify = next(&calls, "Notify");
    service.reply(&notify.header(), &11u32).unwrap();
    assert_eq!(next(&calls, "CloseNotification").body().deserialize::<u32>().unwrap(), 11);
    let mut saw_delivered = false;
    let deadline = Instant::now() + bus::PATIENCE;
    while Instant::now() < deadline && !saw_delivered {
        if let Ok(Event::Delivered(1)) = events.recv_timeout(Duration::from_millis(100)) {
            saw_delivered = true;
        }
    }
    assert!(saw_delivered);
    assert_ne!(connection, 0);
    disconnect(daemon);
}

#[test]
fn event_ffi_fields_match_every_variant() {
    type Parts = (LoomNotificationEventKind, u64, LoomNotificationStatus, bool, usize, usize);
    static PARTS: Mutex<Vec<Parts>> = Mutex::new(Vec::new());
    extern "C" fn record(event: LoomNotificationEvent) {
        PARTS.lock().unwrap().push((event.kind, event.ticket, event.status, event.text.is_some(), event.pending_count, event.delivered_count));
    }

    Event::Ready.send(1, record);
    Event::Completed { ticket: 2, status: LoomNotificationStatus::Rejected }.send(1, record);
    Event::Replied(3, String::new()).send(1, record);
    Event::Sync { pending: vec![4], delivered: vec![5, 6] }.send(1, record);
    Event::Sync { pending: vec![], delivered: vec![] }.send(1, record);
    let expected = [
        (LoomNotificationEventKind::Ready, 0, LoomNotificationStatus::Ok, false, 0, 0),
        (LoomNotificationEventKind::Completed, 2, LoomNotificationStatus::Rejected, false, 0, 0),
        (LoomNotificationEventKind::Replied, 3, LoomNotificationStatus::Ok, true, 0, 0),
        (LoomNotificationEventKind::Sync, 0, LoomNotificationStatus::Ok, false, 1, 2),
        (LoomNotificationEventKind::Sync, 0, LoomNotificationStatus::Ok, false, 0, 0),
    ];
    assert_eq!(*PARTS.lock().unwrap(), expected);
}

#[test]
fn a_frozen_bus_does_not_hold_the_notifications() {
    let _one = ONE_BUS.lock().unwrap();
    let (daemon, address) = bus::testing::daemon();
    let client = bus::testing::client(&address);
    daemon.signal("-STOP");
    let (send, answer) = mpsc::channel();
    let asking = client.clone();
    thread::spawn(move || send.send(connect(asking, ignored()).is_err()));
    assert_eq!(answer.recv_timeout(bus::PATIENCE * 2), Ok(true));
    daemon.signal("-CONT");
    connect(client, ignored()).unwrap();
    disconnect(daemon);
}

#[test]
fn notifications_keep_their_actions_hints_and_replies() {
    let _one = ONE_BUS.lock().unwrap();
    let (daemon, address) = bus::testing::daemon();
    let (service, calls) = server(&address);
    let (receive, events) = told();
    super::super::launcher::identify("telegram");
    let connection = connect(bus::testing::client(&address), receive).unwrap();
    service.reply(&next(&calls, "GetCapabilities").header(), &vec!["actions", "body", "body-markup", "inline-reply", "sound"]).unwrap();
    wait_for(&events, |event| matches!(event, Event::Ready));

    let (post1, text1) = pack_post(
        Some(1),
        "m1",
        "One",
        None,
        "Text",
        None,
        Some("Да"),
        Some(("Reply", "Текст", "Send")),
    );
    assert_eq!(loom_notifications_send(connection, &post1, text1.as_slice().into(), [].as_slice().into()).ticket, 1);

    let bad = LoomNotificationPost { identifier: LoomNotificationRange { start: 10, end: 20 }, ..LoomNotificationPost::default() };
    assert_eq!(loom_notifications_send(connection, &bad, [].as_slice().into(), [].as_slice().into()).status, LoomNotificationStatus::Rejected);

    let (post2, text2) = pack_post(Some(1), "m2", "Two", None, "", Some("default"), None, None);
    assert_eq!(loom_notifications_send(connection, &post2, text2.as_slice().into(), [].as_slice().into()).ticket, 2);

    type Body<'a> = (&'a str, u32, &'a str, &'a str, &'a str, Vec<&'a str>, HashMap<&'a str, Value<'a>>, i32);
    let first = next(&calls, "Notify");
    assert_eq!(first.header().path().unwrap().as_str(), PATH);
    assert_eq!(first.header().interface().unwrap(), SERVICE);
    let second = next(&calls, "Notify");
    assert_eq!(
        first.body().deserialize::<Body>().unwrap(),
        (
            "Telegram",
            0,
            "telegram",
            "One",
            "Text",
            vec!["default", "", "dismiss", "Да", "inline-reply", "Reply"],
            HashMap::from([
                ("category", "im.received".into()),
                ("suppress-sound", true.into()),
                ("desktop-entry", "telegram".into()),
                ("x-kde-reply-placeholder-text", "Текст".into()),
                ("x-kde-reply-submit-button-text", "Send".into()),
            ]),
            -1,
        )
    );
    assert_eq!(
        second.body().deserialize::<Body>().unwrap(),
        (
            "Telegram",
            0,
            "telegram",
            "Two",
            "",
            vec!["default", ""],
            HashMap::from([
                ("category", "im.received".into()),
                ("sound-name", "message-new-instant".into()),
                ("desktop-entry", "telegram".into()),
            ]),
            -1,
        )
    );
    service.reply(&second.header(), &42u32).unwrap();
    service.reply(&first.header(), &5u32).unwrap();
    wait_for(&events, |event| matches!(event, Event::Completed { ticket: 2, status: LoomNotificationStatus::Ok }));
    wait_for(&events, |event| matches!(event, Event::Completed { ticket: 1, status: LoomNotificationStatus::Ok }));
    loom_notifications_remove_delivered(connection, encode_ids(&["m2"]).as_slice().into());
    let close = next(&calls, "CloseNotification");
    assert_eq!(close.body().deserialize::<u32>().unwrap(), 42);
    disconnect(daemon);
}

#[test]
fn only_an_unplayable_file_uses_the_default_sound() {
    let caps = Capabilities::from_strs(&["sound"]);
    let call_good = Call::new(call::Request { title: "T", body: "", sound: Some("/path"), ..Default::default() }, caps);
    let playable = |path: &str| (path == "/path").then(|| "/copy".to_owned());
    let hints = call_good.dbus_hints("app", playable);
    assert_eq!(hints["sound-file"], Value::from("/copy"));
    assert!(!hints.contains_key("sound-name"));
    let call_bad = Call::new(call::Request { title: "T", body: "", sound: Some("/other"), ..Default::default() }, caps);
    let hints = call_bad.dbus_hints("app", playable);
    assert_eq!(hints["sound-name"], Value::from("message-new-instant"));
    assert!(!hints.contains_key("sound-file"));
}

#[test]
fn empty_entry_falls_back_to_host_identity() {
    let _one = ONE_BUS.lock().unwrap();
    let (daemon, address) = bus::testing::daemon();
    let (service, calls) = server(&address);
    let (receive, events) = told();
    super::super::launcher::identify("org.telegram.desktop.desktop");
    let connection = connect(bus::testing::client(&address), receive).unwrap();
    service.reply(&next(&calls, "GetCapabilities").header(), &vec!["body"]).unwrap();
    wait_for(&events, |event| matches!(event, Event::Ready));
    assert_eq!(show(connection, "m1").ticket, 1);
    type Body<'a> = (&'a str, u32, &'a str, &'a str, &'a str, Vec<&'a str>, HashMap<&'a str, Value<'a>>, i32);
    let message = next(&calls, "Notify");
    let body = message.body();
    let (_, _, _, _, _, _, hints, _) = body.deserialize::<Body>().unwrap();
    assert_eq!(hints.get("desktop-entry"), Some(&Value::from("org.telegram.desktop")));
    disconnect(daemon);
}

fn message<B: serde::Serialize + zbus::zvariant::DynamicType>(member: &str, body: &B) -> Message {
    Message::signal(PATH, SERVICE, member).unwrap().build(body).unwrap()
}

fn parsed<B: serde::Serialize + zbus::zvariant::DynamicType>(member: &str, body: &B) -> Option<Signal> {
    signal(member, &message(member, body))
}

#[test]
fn signals_carry_the_server_id() {
    assert_eq!(parsed("NotificationClosed", &(7u32, 2u32)), Some(Signal::Closed(7)));
    assert_eq!(parsed("ActivationToken", &(7u32, "host_TIME5")), Some(Signal::Token(7, "host_TIME5".into())));
    assert_eq!(parsed("ActionInvoked", &(7u32, "default")), Some(Signal::Invoked(7, "default".into())));
    assert_eq!(parsed("NotificationReplied", &(7u32, "да")), Some(Signal::Replied(7, "да".into())));
}

#[test]
fn malformed_signals_are_dropped() {
    assert_eq!(parsed("ActionInvoked", &("7", "default")), None);
    assert_eq!(parsed("NotificationClosed", &(7u32,)), None);
    assert_eq!(parsed("Unknown", &(7u32, 2u32)), None);
    assert_eq!(parsed("NotificationReplied", &(7u32, "a".repeat(TEXT_LIMIT + 1))), None);
}

#[test]
fn inhibited_is_a_flag_or_unknown() {
    for (value, expected) in [(Value::from(true), Some(true)), (Value::from(false), Some(false)), (Value::from("true"), None)] {
        assert_eq!(inhibited(&message("A", &value)), expected);
    }
    assert_eq!(inhibited(&message("A", &true)), None);
}

#[test]
fn capabilities_are_bounded() {
    assert_eq!(capabilities(&message("A", &vec!["body", "actions"])), Some(vec!["body".into(), "actions".into()]));
    assert_eq!(capabilities(&message("A", &vec!["body"; COUNT_LIMIT + 1])), None);
    assert_eq!(capabilities(&message("A", &7u32)), None);
}

#[test]
fn only_the_service_and_bus_errors_are_genuine() {
    for kind in [Type::MethodReturn, Type::Error, Type::Signal] {
        assert!(is_genuine(kind, ":1.7", ":1.7"));
        assert!(!is_genuine(kind, ":1.99", ":1.7"));
        assert!(!is_genuine(kind, "", ""));
        assert_eq!(is_genuine(kind, BUS, ":1.7"), kind == Type::Error);
        assert_eq!(is_genuine(kind, BUS, ""), kind == Type::Error);
    }
}

fn owner_message(sender: &str, path: &str, interface: &str, member: &str, name: &str, old: &str, new: &str) -> Message {
    Message::signal(path, interface, member).unwrap().sender(sender).unwrap().build(&(name, old, new)).unwrap()
}

fn active_alerts() -> Alerts {
    let mut alerts = Alerts::default();
    alerts.show(7);
    alerts.offer(7, "tok".into());
    alerts
}

#[test]
fn owner_change_requires_bus_sender_and_path() {
    let valid = owner_message(BUS, "/org/freedesktop/DBus", BUS, "NameOwnerChanged", SERVICE, ":1.5", ":1.6");
    assert_eq!(bus::owner_change(&valid, SERVICE), Some((":1.5".into(), ":1.6".into())));
    let wrong_path = owner_message(BUS, PATH, BUS, "NameOwnerChanged", SERVICE, ":1.5", ":1.6");
    assert_eq!(bus::owner_change(&wrong_path, SERVICE), None);
    let wrong_sender = owner_message(":1.5", "/org/freedesktop/DBus", BUS, "NameOwnerChanged", SERVICE, ":1.5", ":1.6");
    assert_eq!(bus::owner_change(&wrong_sender, SERVICE), None);
    let wrong_interface = owner_message(BUS, "/org/freedesktop/DBus", SERVICE, "NameOwnerChanged", SERVICE, ":1.5", ":1.6");
    assert_eq!(bus::owner_change(&wrong_interface, SERVICE), None);
    let wrong_member = owner_message(BUS, "/org/freedesktop/DBus", BUS, "Other", SERVICE, ":1.5", ":1.6");
    assert_eq!(bus::owner_change(&wrong_member, SERVICE), None);
    let wrong_service = owner_message(BUS, "/org/freedesktop/DBus", BUS, "NameOwnerChanged", "org.example.Other", ":1.5", ":1.6");
    assert_eq!(bus::owner_change(&wrong_service, SERVICE), None);
}

#[test]
fn stale_owner_changes_are_ignored() {
    for (old, new) in [(":1.4", ""), (":1.4", ":1.6"), (":1.4", ":1.5"), ("", ":1.4"), ("", ":1.5")] {
        let mut owner = ":1.5".to_owned();
        let mut alerts = active_alerts();
        let mut caps = Some(LateCapabilities::Asked(42));
        assert_eq!(owner_changed(&mut owner, &mut alerts, &mut caps, old, new), None);
        assert_eq!(owner, ":1.5");
        assert!(matches!(caps, Some(LateCapabilities::Asked(42))));
        assert_eq!(alerts.invoke(7).as_deref(), Some("tok"));
        alerts.offer(7, "tok2".into());
        assert_eq!(alerts.invoke(7).as_deref(), Some("tok2"));
    }
}

#[test]
fn duplicate_owner_changes_are_ignored() {
    let mut owner = ":1.5".to_owned();
    let mut alerts = active_alerts();
    let mut caps = Some(LateCapabilities::Asked(42));
    assert_eq!(owner_changed(&mut owner, &mut alerts, &mut caps, ":1.5", ":1.5"), None);
    assert_eq!(owner, ":1.5");
    assert!(matches!(caps, Some(LateCapabilities::Asked(42))));
    assert_eq!(alerts.invoke(7).as_deref(), Some("tok"));

    let mut empty = String::new();
    let mut empty_alerts = active_alerts();
    let mut empty_caps = Some(LateCapabilities::Asked(7));
    assert_eq!(owner_changed(&mut empty, &mut empty_alerts, &mut empty_caps, "", ""), None);
    assert_eq!(empty, "");
    assert!(matches!(empty_caps, Some(LateCapabilities::Asked(7))));
    assert_eq!(empty_alerts.invoke(7).as_deref(), Some("tok"));
}

#[test]
fn genuine_acquire_updates_owner_and_preserves_capabilities() {
    let mut owner = String::new();
    let mut alerts = active_alerts();
    let mut caps = Some(LateCapabilities::Asked(42));
    assert_eq!(owner_changed(&mut owner, &mut alerts, &mut caps, "", ":1.5"), Some(false));
    assert_eq!(owner, ":1.5");
    assert!(matches!(caps, Some(LateCapabilities::Asked(42))));
    assert_eq!(alerts.invoke(7), None);
    alerts.offer(7, "late".into());
    assert_eq!(alerts.invoke(7), None);
}

#[test]
fn genuine_loss_clears_owner_alerts_and_capabilities() {
    let mut owner = ":1.5".to_owned();
    let mut alerts = active_alerts();
    let mut caps = Some(LateCapabilities::Asked(42));
    assert_eq!(owner_changed(&mut owner, &mut alerts, &mut caps, ":1.5", ""), Some(true));
    assert_eq!(owner, "");
    assert!(caps.is_none());
    assert_eq!(alerts.invoke(7), None);
    alerts.offer(7, "late".into());
    assert_eq!(alerts.invoke(7), None);
}

#[test]
fn genuine_replacement_updates_owner_and_resets_alerts_and_capabilities() {
    let mut owner = ":1.5".to_owned();
    let mut alerts = active_alerts();
    let mut caps = Some(LateCapabilities::Asked(42));
    assert_eq!(owner_changed(&mut owner, &mut alerts, &mut caps, ":1.5", ":1.6"), Some(true));
    assert_eq!(owner, ":1.6");
    assert!(caps.is_none());
    assert_eq!(alerts.invoke(7), None);
    alerts.offer(7, "late".into());
    assert_eq!(alerts.invoke(7), None);
}

#[test]
fn start_leaves_slot_empty_and_emits_nothing_when_spawn_fails() {
    use std::sync::atomic::AtomicBool;

    let slot = Mutex::new(None);
    let emitted = Arc::new(AtomicBool::new(false));
    let emitted_in = emitted.clone();
    let result = start(
        &slot,
        (),
        |_| Err(io::Error::new(io::ErrorKind::WouldBlock, "spawn failed")),
        move || {
            emitted_in.store(true, Ordering::SeqCst);
        },
    );
    assert!(result.is_err());
    assert!(slot.lock().unwrap().is_none());
    assert!(!emitted.load(Ordering::SeqCst));
}

#[test]
fn start_installs_slot_before_listener_runs_and_clears_on_exit() {
    static SLOT: Mutex<Option<()>> = Mutex::new(None);
    *SLOT.lock().unwrap() = None;
    let (started_tx, started_rx) = mpsc::channel();
    let (done_tx, done_rx) = mpsc::channel();
    let result = start(
        &SLOT,
        (),
        |task| {
            thread::spawn(move || {
                started_tx.send(()).unwrap();
                task();
            });
            started_rx.recv_timeout(Duration::from_secs(5)).unwrap();
            thread::sleep(Duration::from_millis(20));
            Ok(())
        },
        move || {
            let installed = SLOT.lock().unwrap().is_some();
            SLOT.lock().unwrap().take();
            done_tx.send(installed).unwrap();
        },
    );
    assert!(result.is_ok());
    assert_eq!(done_rx.recv_timeout(Duration::from_secs(5)), Ok(true));
    assert!(SLOT.lock().unwrap().is_none());
}

#[test]
fn pending_replies_fail_on_bus_disconnect_and_subsequent_calls_return_unavailable() {
    let _one = ONE_BUS.lock().unwrap();
    let (daemon, address) = bus::testing::daemon();
    let (service, calls) = server(&address);
    let (receive, events) = told();
    let connection = connect(bus::testing::client(&address), receive).unwrap();
    service.reply(&next(&calls, "GetCapabilities").header(), &vec!["body"]).unwrap();
    wait_for(&events, |event| matches!(event, Event::Ready));
    assert_eq!(show(connection, "m1").ticket, 1);
    next(&calls, "Notify");

    drop(daemon);
    assert_eq!(wait_for(&events, |event| matches!(event, Event::Completed { ticket: 1, status: LoomNotificationStatus::Cancelled })), Event::Completed { ticket: 1, status: LoomNotificationStatus::Cancelled });
    assert_eq!(wait_for(&events, |event| matches!(event, Event::Lost)), Event::Lost);
    assert!(lock().is_none());
    assert_eq!(show(connection, "m2").status, LoomNotificationStatus::Unavailable);
    assert!(events.try_recv().is_err());
}

#[test]
fn notification_bus_text_and_markup_escape_combining_marks() {
    let caps = Capabilities::from_strs(&["actions", "body", "body-markup", "inline-reply", "sound"]);
    let reply = call::Reply { title: "R\0\u{0301}eply", placeholder: "P\0\u{0301}lace", submit: "S\0\u{0301}end" };
    let request = call::Request {
        title: "A\0\u{0301}B",
        subtitle: Some("S<\u{0301}b>"),
        body: "x&\u{0301}y>\u{0301}z\0\u{0301}!",
        sound: Some("/\u{0301}tmp/a\0\u{0301}.wav"),
        dismiss: Some("D\0\u{0301}ismiss"),
        reply: Some(reply),
    };
    let call = Call::new(request, caps);
    assert!(!call.summary.as_bytes().contains(&0));
    assert!(call.summary.contains('\u{FFFD}'));
    assert!(!call.body.as_bytes().contains(&0));
    assert!(!call.body.as_bytes().contains(&b'<'));
    assert!(!call.body.as_bytes().contains(&b'>'));
    assert!(call.body.contains("&lt;\u{0301}b&gt;"));
    assert!(call.body.contains("&amp;\u{0301}y&gt;\u{0301}z\u{FFFD}\u{0301}!"));
    for item in call.dbus_actions() {
        assert!(!item.as_bytes().contains(&0));
    }
    assert_eq!(call.hints.get("sound-file"), None);
    assert_eq!(call.hints.get("sound-name"), Some(&Hint::Text("message-new-instant".into())));
}

#[test]
fn notification_sound_with_leading_slash_and_combining_mark_without_nul_is_accepted_as_file() {
    let caps = Capabilities::from_strs(&["sound"]);
    let sound_path = "/\u{0301}usr/share/sounds/ping.wav";
    let call = Call::new(call::Request { title: "T", body: "B", sound: Some(sound_path), ..Default::default() }, caps);
    assert_eq!(call.hints.get("sound-file"), Some(&Hint::Text(sound_path.into())));
}

#[test]
fn call_uses_only_what_the_server_supports() {
    let full = Capabilities::from_strs(&["actions", "body", "body-markup", "inline-reply", "sound"]);
    let reply = call::Reply { title: "Reply", placeholder: "Message", submit: "Send" };
    let request = call::Request {
        title: "A & B",
        subtitle: Some("Group"),
        body: "1 < 2 & 3",
        sound: Some("default"),
        dismiss: Some("Read"),
        reply: Some(reply),
    };
    let rich = Call::new(request, full);
    assert_eq!(rich.summary, "A & B");
    assert_eq!(rich.body, "Group\n1 &lt; 2 &amp; 3");
    assert_eq!(rich.dbus_actions(), vec!["default", "", "dismiss", "Read", "inline-reply", "Reply"]);
    assert_eq!(
        rich.hints,
        BTreeMap::from([
            ("category", Hint::Text("im.received".into())),
            ("sound-name", Hint::Text("message-new-instant".into())),
            ("x-kde-reply-placeholder-text", Hint::Text("Message".into())),
            ("x-kde-reply-submit-button-text", Hint::Text("Send".into())),
        ])
    );
    let plain = Call::new(request, Capabilities::from_strs(&["body", "actions"]));
    assert_eq!(plain.body, "Group\n1 < 2 & 3");
    assert_eq!(plain.dbus_actions(), vec!["default", "", "dismiss", "Read"]);
    assert_eq!(plain.hints, BTreeMap::from([("category", Hint::Text("im.received".into()))]));
    let bare = Call::new(request, Capabilities::default());
    assert_eq!(bare.body, "");
    assert!(bare.actions.is_empty());
}

#[test]
fn bus_strings_keep_text_after_embedded_nulls() {
    let full = Capabilities::from_strs(&["actions", "body", "body-markup", "inline-reply", "sound"]);
    let reply = call::Reply { title: "Re\0ply", placeholder: "Ty\0pe", submit: "Se\0nd" };
    let request = call::Request {
        title: "A\0B",
        subtitle: Some("C\0D"),
        body: "1\0<2",
        sound: Some("/tmp/a\0b.ogg"),
        dismiss: Some("Re\0ad"),
        reply: Some(reply),
    };
    let call = Call::new(request, full);
    assert_eq!(call.summary, "A\u{FFFD}B");
    assert_eq!(call.body, "C\u{FFFD}D\n1\u{FFFD}&lt;2");
    assert_eq!(call.dbus_actions(), vec!["default", "", "dismiss", "Re\u{FFFD}ad", "inline-reply", "Re\u{FFFD}ply"]);
    assert_eq!(call.hints.get("x-kde-reply-placeholder-text"), Some(&Hint::Text("Ty\u{FFFD}pe".into())));
    assert_eq!(call.hints.get("x-kde-reply-submit-button-text"), Some(&Hint::Text("Se\u{FFFD}nd".into())));
    assert_eq!(call.hints.get("sound-file"), None);
    assert_eq!(call.hints.get("sound-name"), Some(&Hint::Text("message-new-instant".into())));
    let plain = Call::new(call::Request { reply: None, ..request }, Capabilities::from_strs(&["body"]));
    assert_eq!(plain.body, "C\u{FFFD}D\n1\u{FFFD}<2");
}

#[test]
fn sound_hints_match_request() {
    let full = Capabilities::from_strs(&["sound"]);
    let hints = |sound| Call::new(call::Request { title: "", body: "", sound, ..Default::default() }, full).hints;
    assert_eq!(hints(None).get("suppress-sound"), Some(&Hint::Flag(true)));
    assert_eq!(hints(Some("/tmp/a.ogg")).get("sound-file"), Some(&Hint::Text("/tmp/a.ogg".into())));
    assert_eq!(hints(Some("note")).get("sound-name"), Some(&Hint::Text("message-new-instant".into())));
}

#[derive(Clone)]
struct StoreLog {
    caps: Capabilities,
    reply: Option<OwnedReply>,
    store: Store,
    labels: HashMap<u64, String>,
    commands: Vec<String>,
    events: Vec<String>,
}

impl StoreLog {
    fn new(caps: Capabilities, reply: Option<OwnedReply>) -> Self {
        Self { caps, reply, store: Store::default(), labels: HashMap::new(), commands: Vec::new(), events: Vec::new() }
    }

    fn full() -> Self {
        Self::new(Capabilities::from_strs(&["actions", "body", "body-markup", "inline-reply", "sound"]), None)
    }

    fn full_with_reply() -> Self {
        Self::new(
            Capabilities::from_strs(&["actions", "body", "body-markup", "inline-reply", "sound"]),
            Some(OwnedReply { title: "Reply".into(), placeholder: "Message".into(), submit: "Send".into() }),
        )
    }

    fn delivered(&self) -> Vec<String> {
        self.store.delivered().into_iter().filter_map(|t| self.labels.get(&t).cloned()).collect()
    }

    fn pending(&self) -> Vec<String> {
        self.store.pending().into_iter().filter_map(|t| self.labels.get(&t).cloned()).collect()
    }

    fn post_opts(&mut self, id: &str, account: i64, dismiss: Option<&str>) {
        let req = OwnedRequest { title: String::new(), subtitle: None, body: String::new(), sound: None, dismiss: dismiss.map(str::to_owned), reply: self.reply.clone() };
        let call = Call::new(req.as_ref(), self.caps);
        let actions: Vec<Action> = call.actions.iter().map(|(a, _)| *a).collect();
        let update = self.store.post(Key::new(Some(account), id), &actions).unwrap();
        if let Some(Command::Notify { ticket, .. }) = update.commands.first() {
            self.labels.insert(*ticket, format!("{id}/{account}"));
        }
        self.record(update);
    }

    fn post(&mut self, id: &str) {
        self.post_opts(id, 1, None);
    }

    fn deliver(&mut self, id: &str, shown: u32, replacing: bool) {
        self.post(id);
        self.acknowledge(1, shown);
        if replacing {
            self.post(id);
        }
    }

    fn acknowledge(&mut self, ticket: u64, id: u32) {
        let update = self.store.acknowledge(ticket, id);
        self.record(update);
    }

    fn fail(&mut self, ticket: u64) {
        let update = self.store.fail(ticket);
        self.record(update);
    }

    fn invoke(&mut self, id: u32, action: &str) {
        let update = self.store.invoked(id, action);
        self.record(update);
    }

    fn reply(&mut self, id: u32, text: &str) {
        let update = self.store.replied(id, text);
        self.record(update);
    }

    fn remove_delivered(&mut self, id: &str) {
        let update = self.store.remove_delivered(&[id]);
        self.record(update);
    }

    fn record(&mut self, update: Update) {
        for command in update.commands {
            match command {
                Command::Notify { ticket, replaces } => self.commands.push(format!("notify {ticket} replaces {replaces}")),
                Command::Close(id) => self.commands.push(format!("close {id}")),
            }
        }
        for event in update.events {
            match event {
                StoreEvent::Delivered(ticket) => self.events.push(format!("delivered {}", self.labels[&ticket])),
                StoreEvent::Response(ticket, Response::Opened) => self.events.push(format!("opened {}", self.labels[&ticket])),
                StoreEvent::Response(ticket, Response::Replied(text)) => self.events.push(format!("replied {text} {}", self.labels[&ticket])),
                StoreEvent::Response(ticket, Response::Dismissed) => self.events.push(format!("dismissed {}", self.labels[&ticket])),
            }
        }
    }
}

#[test]
fn store_the_same_identifier_in_two_accounts_stays_separate() {
    let mut log = StoreLog::full();
    log.post_opts("m1", 1, None);
    log.post_opts("m1", 2, None);
    log.acknowledge(1, 10);
    log.acknowledge(2, 11);
    assert_eq!(log.commands, ["notify 1 replaces 0", "notify 2 replaces 0"]);
    log.invoke(11, "default");
    assert_eq!(log.events, ["delivered m1/1", "delivered m1/2", "opened m1/2"]);
    assert_eq!(log.delivered(), ["m1/1"]);
}

#[test]
fn store_replacement_keeps_one_record_when_acknowledgements_arrive_out_of_order() {
    let mut log = StoreLog::full();
    log.post("m1");
    log.post("m1");
    log.acknowledge(2, 21);
    log.acknowledge(1, 20);
    assert_eq!(log.commands, ["notify 1 replaces 0", "notify 2 replaces 0", "close 20"]);
    assert_eq!(log.delivered(), ["m1/1"]);
    log.post("m1");
    log.post("m1");
    log.acknowledge(4, 21);
    log.acknowledge(3, 21);
    assert_eq!(&log.commands[log.commands.len() - 2..], ["notify 3 replaces 21", "notify 4 replaces 21"]);
    assert_eq!(log.delivered(), ["m1/1"]);
    assert!(log.pending().is_empty());
}

#[test]
fn store_removal_before_delivery_closes_the_late_notification() {
    let mut log = StoreLog::full();
    log.post("m1");
    assert_eq!(log.store.remove_pending(&["m1"]), [1]);
    assert!(log.pending().is_empty());
    log.acknowledge(1, 30);
    assert_eq!(log.commands.last().map(String::as_str), Some("close 30"));
    assert!(log.events.is_empty());
    assert!(log.delivered().is_empty());
}

#[test]
fn store_removing_a_replacement_also_closes_the_alert_it_overwrote() {
    let mut log = StoreLog::full();
    log.deliver("m1", 30, true);
    log.store.remove_pending(&["m1"]);
    log.acknowledge(2, 30);
    assert_eq!(log.commands.last().map(String::as_str), Some("close 30"));
    assert!(log.delivered().is_empty());
}

#[test]
fn store_removing_a_delivered_alert_keeps_its_replacement() {
    let mut log = StoreLog::full();
    log.deliver("m1", 30, true);
    log.remove_delivered("m1");
    assert_eq!(log.commands.last().map(String::as_str), Some("notify 2 replaces 30"));
    log.acknowledge(2, 30);
    assert_eq!(log.delivered(), ["m1/1"]);
    log.post("m1");
    log.remove_delivered("m1");
    log.fail(3);
    assert_eq!(log.commands.last().map(String::as_str), Some("close 30"));
    assert!(log.delivered().is_empty() && log.pending().is_empty());
}

#[test]
fn store_replacement_with_new_id_closes_only_removed_alerts() {
    let mut original = StoreLog::full();
    original.deliver("m1", 30, true);
    let calls = original.commands.clone();
    let mut normal = original.clone();
    normal.acknowledge(2, 31);
    assert_eq!(normal.commands, calls);
    assert_eq!(normal.delivered(), ["m1/1"]);

    original.remove_delivered("m1");
    for cancelled in [false, true] {
        let mut log = original.clone();
        if cancelled {
            log.store.remove_pending(&["m1"]);
        }
        let mut closed = log.clone();
        closed.store.closed(30);
        closed.acknowledge(2, 31);
        let mut expected_closed = calls.clone();
        if cancelled {
            expected_closed.push("close 31".into());
        }
        assert_eq!(closed.commands, expected_closed);

        log.acknowledge(2, 31);
        let mut expected = calls.clone();
        expected.push("close 30".into());
        if cancelled {
            expected.push("close 31".into());
        }
        assert_eq!(log.commands, expected);
        assert_eq!(log.delivered(), if cancelled { Vec::<String>::new() } else { vec!["m1/1".into()] });
        assert!(log.pending().is_empty());
    }
}

#[test]
fn store_closed_alert_is_not_closed_again_when_cancelled_replacement_fails() {
    let mut log = StoreLog::full();
    log.deliver("m1", 30, true);
    log.remove_delivered("m1");
    log.store.remove_pending(&["m1"]);
    log.store.closed(30);
    log.fail(2);
    assert_eq!(log.commands, ["notify 1 replaces 0", "notify 2 replaces 30"]);
}

#[test]
fn store_losing_the_server_drops_every_record_and_returns_unsent_posts() {
    let mut log = StoreLog::full();
    log.deliver("old", 5, false);
    log.post("new");
    assert_eq!(log.store.server_lost(), [2]);
    assert!(log.delivered().is_empty() && log.pending().is_empty());
    log.post("new");
    assert_eq!(log.commands.last().map(String::as_str), Some("notify 3 replaces 0"));
    log.acknowledge(2, 5);
    assert!(log.delivered().is_empty());
    log.acknowledge(3, 5);
    assert_eq!(log.delivered(), ["new/1"]);
    log.invoke(5, "default");
    assert_eq!(log.events, ["delivered old/1", "delivered new/1", "opened new/1"]);
}

#[test]
fn store_early_actions_use_only_buttons_offered_by_the_matching_post() {
    let mut log = StoreLog::full_with_reply();
    log.post_opts("a", 1, Some("Read"));
    log.reply = None;
    log.post("b");
    log.reply(8, "wrong account");
    log.invoke(8, "dismiss");
    log.invoke(8, "default");
    log.invoke(7, "dismiss");
    log.invoke(7, "dismiss");
    log.acknowledge(2, 8);
    log.acknowledge(1, 7);
    assert_eq!(log.events, ["delivered b/1", "opened b/1", "delivered a/1", "dismissed a/1"]);
    assert_eq!(&log.commands[log.commands.len() - 2..], ["close 8", "close 7"]);
}

#[test]
fn store_early_signals_cannot_answer_later_posts_or_survive_restart() {
    let mut log = StoreLog::full_with_reply();
    log.post("first");
    log.reply(5, "old");
    log.post("later");
    log.acknowledge(2, 5);
    log.invoke(6, "default");
    let _ = log.store.server_lost();
    log.post("restarted");
    log.acknowledge(3, 6);
    assert_eq!(log.events, ["delivered later/1", "delivered restarted/1"]);
    assert_eq!(log.delivered(), ["restarted/1"]);
}

#[test]
fn store_cancelled_superseded_and_failed_posts_discard_early_replies() {
    let mut log = StoreLog::full_with_reply();
    log.post("cancelled");
    log.reply(1, "cancelled");
    log.store.remove_pending(&["cancelled"]);
    log.acknowledge(1, 1);
    log.post("failed");
    log.reply(2, "failed");
    log.fail(2);
    log.post("edited");
    log.reply(3, "old");
    log.post("edited");
    log.acknowledge(3, 3);
    log.acknowledge(4, 4);
    assert_eq!(log.events, ["delivered edited/1"]);
    assert_eq!(log.delivered(), ["edited/1"]);
}

#[test]
fn store_close_before_action_and_oversized_early_reply_are_ignored() {
    let mut log = StoreLog::full_with_reply();
    log.post("a");
    log.store.closed(1);
    log.invoke(1, "default");
    log.acknowledge(1, 1);
    log.post("b");
    log.reply(2, &"🦋".repeat(4097));
    log.reply(2, "valid");
    log.acknowledge(2, 2);
    assert_eq!(log.events, ["delivered a/1", "delivered b/1", "replied valid b/1"]);
    let closes: Vec<_> = log.commands.iter().filter(|c| c.starts_with("close")).collect();
    assert_eq!(closes, ["close 2"]);
}

#[test]
fn store_early_action_limit_resets_when_the_last_post_fails() {
    let mut log = StoreLog::full();
    log.post("lost");
    for id in 1..=64 {
        log.invoke(id, "default");
    }
    log.fail(1);
    log.post("new");
    log.invoke(65, "default");
    log.acknowledge(2, 65);
    assert_eq!(log.events, ["delivered new/1", "opened new/1"]);
}

#[test]
fn store_each_action_is_reported_once() {
    let mut log = StoreLog::full();
    log.deliver("m1", 1, false);
    log.invoke(1, "snooze");
    log.invoke(2, "default");
    log.invoke(1, "dismiss");
    assert_eq!(log.events, ["delivered m1/1"]);
    log.invoke(1, "default");
    log.invoke(1, "default");
    log.store.closed(1);
    assert_eq!(log.events, ["delivered m1/1", "opened m1/1"]);
    assert!(log.delivered().is_empty());
}

#[test]
fn store_dismiss_button_and_reply() {
    let mut log = StoreLog::full_with_reply();
    log.post_opts("m1", 1, Some("Read"));
    log.post("m2");
    log.acknowledge(1, 1);
    log.acknowledge(2, 2);
    log.invoke(1, "dismiss");
    log.reply(2, "");
    log.reply(2, " \n\t");
    assert_eq!(log.delivered(), ["m2/1"]);
    log.reply(2, " hi ");
    log.reply(2, "again");
    assert_eq!(&log.events[log.events.len() - 2..], ["dismissed m1/1", "replied  hi  m2/1"]);
    let mut unsupported = StoreLog::new(
        Capabilities::from_strs(&["actions"]),
        Some(OwnedReply { title: "Reply".into(), placeholder: "Message".into(), submit: "Send".into() }),
    );
    unsupported.deliver("m1", 1, false);
    unsupported.reply(1, "hi");
    assert_eq!(unsupported.events, ["delivered m1/1"]);
    assert_eq!(unsupported.delivered(), ["m1/1"]);
}

#[test]
fn store_an_alert_closed_by_the_user_leaves_no_record_and_no_response() {
    let mut log = StoreLog::full();
    log.deliver("m1", 1, false);
    log.store.closed(1);
    log.post("m2");
    log.store.closed(2);
    log.acknowledge(2, 2);
    assert_eq!(log.events, ["delivered m1/1", "delivered m2/1"]);
    assert!(log.delivered().is_empty() && log.pending().is_empty());
}

#[test]
fn store_closing_the_old_id_keeps_a_replacement_with_a_new_id() {
    let mut log = StoreLog::full();
    log.deliver("m1", 30, true);
    log.store.closed(30);
    log.acknowledge(2, 31);
    assert_eq!(log.delivered(), ["m1/1"]);
    log.post("m1");
    assert_eq!(log.commands.last().map(String::as_str), Some("notify 3 replaces 31"));
    log.store.closed(31);
    log.post("m1");
    assert_eq!(log.commands.last().map(String::as_str), Some("notify 4 replaces 0"));
}

#[test]
fn store_a_failed_post_leaves_no_record() {
    let mut log = StoreLog::full();
    log.post("m1");
    log.fail(1);
    log.post("m2");
    log.acknowledge(2, 0);
    assert!(log.delivered().is_empty() && log.pending().is_empty() && log.events.is_empty());
}

#[test]
fn store_ticket_exhaustion_preserves_the_store() {
    let mut store = Store { last_ticket: u64::MAX - 1, ..Store::default() };
    let key = Key::new(None, "a");
    store.post(key.clone(), &[]).unwrap();
    assert_eq!(store.post(key, &[]), None);
    assert_eq!(store.pending(), [u64::MAX]);
}

#[test]
fn store_a_banner_that_is_given_twice_belongs_to_the_newest_message() {
    const FULL: &[Action] = &[Action::Open, Action::Reply];
    let [old, new] = [1, 2].map(|account| Key::new(Some(account), "m"));
    let mut store = Store::default();
    store.post(old.clone(), FULL).unwrap();
    store.acknowledge(1, 5);
    store.post(new.clone(), FULL).unwrap();
    assert_eq!(store.acknowledge(2, 5).events, [StoreEvent::Delivered(2)]);
    assert_eq!(store.delivered(), [2]);
    assert_eq!(store.held(), [(2, true)]);
    assert_eq!(store.replied(5, "Hi").events, [StoreEvent::Response(2, Response::Replied("Hi".into()))]);

    let mut store = Store::default();
    store.post(old.clone(), FULL).unwrap();
    store.acknowledge(1, 5);
    store.post(new.clone(), FULL).unwrap();
    store.post(old.clone(), FULL).unwrap();
    store.acknowledge(2, 5);
    assert_eq!((store.pending(), store.delivered()), (vec![3], vec![2]));
    assert_eq!(store.acknowledge(3, 6).commands, []);
    assert_eq!(store.delivered(), [2, 3]);
    assert_eq!(store.invoked(6, "default").events, [StoreEvent::Response(3, Response::Opened)]);

    let mut store = Store::default();
    for key in [&old, &old, &new] {
        store.post(key.clone(), FULL).unwrap();
    }
    store.acknowledge(1, 5);
    assert_eq!(store.acknowledge(3, 5).events, [StoreEvent::Delivered(3)]);
    assert_eq!(store.held(), [(2, true), (3, true)]);
    assert_eq!(store.fail(2), Update::default());
    assert_eq!((store.pending(), store.delivered()), (vec![], vec![3]));
}

#[test]
fn store_held_tickets_say_when_a_picture_is_no_longer_shown() {
    const FULL: &[Action] = &[Action::Open, Action::Reply];
    let key = Key::new(None, "e\u{301}");
    let mut store = Store::default();
    store.post(key, FULL).unwrap();
    store.post(Key::new(None, "\u{e9}"), FULL).unwrap();
    assert_eq!(store.held(), [(1, true), (2, true)]);
    store.acknowledge(1, 7);
    store.closed(7);
    assert_eq!(store.held(), [(1, false), (2, true)]);
    let copy = store.clone();
    assert_eq!(store.acknowledge(2, 8).superseded, [1]);
    assert_eq!((store.held(), copy.held()), (vec![(2, true)], vec![(1, false), (2, true)]));
}

#[test]
fn store_early_response_is_for_one_ticket_only() {
    const FULL: &[Action] = &[Action::Open, Action::Reply];
    let mut store = Store::default();
    let key = Key::new(None, "1");
    store.post(key.clone(), FULL).unwrap();
    store.replied(10, "👩‍💻");
    store.replied(10, "second");
    let u = store.acknowledge(1, 10);
    assert_eq!(u.events, [StoreEvent::Delivered(1), StoreEvent::Response(1, Response::Replied("👩‍💻".into()))]);
    assert_eq!(u.commands, [Command::Close(10)]);
    store.post(key, FULL).unwrap();
    assert_eq!(store.acknowledge(2, 10).events, [StoreEvent::Delivered(2)]);
}

#[test]
fn store_replacement_failure_restores_earlier_banner() {
    const FULL: &[Action] = &[Action::Open, Action::Reply];
    let mut store = Store::default();
    let key = Key::new(None, "1");
    store.post(key.clone(), FULL).unwrap();
    store.post(key, FULL).unwrap();
    assert_eq!(store.acknowledge(1, 20), Update::default());
    assert_eq!(store.fail(2).events, [StoreEvent::Delivered(1)]);
    assert_eq!(store.delivered(), [1]);
}

#[test]
fn store_replacing_and_removing_a_banner_releases_its_id_across_accounts() {
    const FULL: &[Action] = &[Action::Open, Action::Reply];
    let mut store = Store::default();
    let first = Key::new(Some(1), "e\u{301}");
    let second = Key::new(Some(2), "é");
    store.post(first.clone(), FULL).unwrap();
    store.acknowledge(1, 10);
    store.post(first.clone(), FULL).unwrap();
    store.acknowledge(2, 20);
    store.closed(10);
    assert_eq!(store.delivered(), [2]);

    store.post(second.clone(), FULL).unwrap();
    store.acknowledge(3, 10);
    assert_eq!(store.remove_delivered(&["é"]).commands, [Command::Close(20), Command::Close(10)]);
    store.post(first.clone(), FULL).unwrap();
    store.acknowledge(4, 10);
    store.post(second, FULL).unwrap();
    store.acknowledge(5, 20);
    assert_eq!(store.invoked(10, "default").events, [StoreEvent::Response(4, Response::Opened)]);
    assert_eq!(store.delivered(), [5]);
    store.server_lost();
    store.post(first, FULL).unwrap();
    store.acknowledge(6, 20);
    assert_eq!(store.delivered(), [6]);
}

mod recorded {
    use super::*;
    use std::fmt::Write;

    fn hex(s: &str) -> String {
        let mut out = String::new();
        for b in s.bytes() {
            write!(out, "{b:02x}").unwrap();
        }
        out
    }

    fn text(i: usize) -> &'static str {
        match i {
            0 => "",
            1 => "  \t\r\n",
            2 => "ab\0cd <1>&",
            3 => "👩‍💻🇵🇱",
            4 => "أهلا\r\nשלום",
            5 => "e\u{301}",
            6 => "é",
            7 => " \u{301}\u{a0}",
            8 => "/tmp/ping",
            9 => "C:\\Music",
            10 => "/a\0b",
            11 => "default",
            12 => "\u{2003}\u{a0}",
            13 => "\\file",
            14 => " <a> & b",
            _ => "Hi",
        }
    }

    fn call(flags: usize, n: usize) -> Call {
        let caps = Capabilities {
            actions: flags & 1 != 0,
            body: flags & 2 != 0,
            body_markup: flags & 4 != 0,
            inline_reply: flags & 8 != 0,
            sound: flags & 16 != 0,
            inhibitions: flags & 32 != 0,
        };
        let get = |i: usize| text((n >> (4 * i)) & 15);
        Call::new(
            call::Request {
                title: get(0),
                subtitle: (flags & 64 != 0).then(|| get(1)),
                body: get(2),
                sound: (flags & 128 != 0).then(|| get(3)),
                dismiss: (flags & 256 != 0).then(|| get(4)),
                reply: (flags & 512 != 0).then(|| call::Reply { title: get(5), placeholder: get(6), submit: get(7) }),
            },
            caps,
        )
    }

    fn payload(flags: usize, n: usize) -> String {
        let c = call(flags, n);
        let mut result = format!("{}:{}", hex(&c.summary), hex(&c.body));
        for (a, label) in c.actions {
            write!(result, "+{}:{}", a.name(), hex(&label)).unwrap();
        }
        for (k, v) in c.hints {
            let value = match v {
                Hint::Text(t) => hex(&t),
                Hint::Flag(b) => b.to_string(),
            };
            write!(result, "/{k}:{value}").unwrap();
        }
        result
    }

    fn list(values: &[u64]) -> String {
        values.iter().map(u64::to_string).collect::<Vec<_>>().join(",")
    }

    fn key(n: u64) -> Key {
        Key::new((n >= 2).then_some((n / 2) as i64), ["0", "1"][(n % 2) as usize])
    }

    fn offered(call: &Call) -> Vec<Action> {
        call.actions.iter().map(|(action, _)| *action).collect()
    }

    fn append(out: &mut String, u: Update) {
        for command in u.commands {
            match command {
                Command::Notify { ticket, replaces } => write!(out, "n{ticket}:{replaces}").unwrap(),
                Command::Close(id) => write!(out, "c{id}").unwrap(),
            }
        }
        for event in u.events {
            match event {
                StoreEvent::Delivered(t) => write!(out, "d{t}").unwrap(),
                StoreEvent::Response(t, Response::Opened) => write!(out, "o{t}").unwrap(),
                StoreEvent::Response(t, Response::Dismissed) => write!(out, "x{t}").unwrap(),
                StoreEvent::Response(t, Response::Replied(s)) => write!(out, "r{t}:{}", hex(&s)).unwrap(),
            }
        }
        if !u.superseded.is_empty() {
            let mut tickets = u.superseded;
            tickets.sort_unstable();
            write!(out, "s{}", list(&tickets)).unwrap();
        }
    }

    pub(super) fn answer(line: &str) -> String {
        let mut store = Store::default();
        let mut out = String::new();
        for op in line.split_whitespace() {
            let (a, b) = op[1..].split_once(',').unwrap();
            let a = a.parse::<u64>().unwrap();
            let b = b.parse::<u32>().unwrap();
            let id = a as u32;
            let names = [a.to_string(), b.to_string()];
            let names = [names[0].as_str(), names[1].as_str()];
            match op.as_bytes()[0] {
                b't' => return payload(a as usize, b as usize),
                b'p' => {
                    append(&mut out, store.post(key(a), &offered(&call(b as usize, 0))).unwrap());
                }
                b'a' => append(&mut out, store.acknowledge(a, b)),
                b'f' => append(&mut out, store.fail(a)),
                b'o' => append(&mut out, store.invoked(id, ["default", "dismiss", "inline-reply", "unknown"][b as usize])),
                b'r' => {
                    let s = match b {
                        16 | 17 => "a".repeat(16384 + (b - 16) as usize),
                        _ => text(b as usize).into(),
                    };
                    append(&mut out, store.replied(id, &s));
                }
                b'c' => store.closed(id),
                b'l' => write!(out, "l{}", list(&store.server_lost())).unwrap(),
                b'm' => write!(out, "m{}", list(&store.remove_pending(&names))).unwrap(),
                b'd' => append(&mut out, store.remove_delivered(&names)),
                b'k' => {
                    let cancel = store.cancel_pending(&names);
                    write!(out, "k{}", list(&cancel.tickets)).unwrap();
                    for (ticket, id) in cancel.banners {
                        write!(out, "b{ticket}:{id}").unwrap();
                    }
                }
                _ => unreachable!(),
            }
            write!(out, "[{};{}]", list(&store.pending()), list(&store.delivered())).unwrap();
        }
        out
    }
}

#[test]
fn store_recorded_calls_and_sequences() {
    let records = include_str!("swift_recorded.txt");
    for line in records.lines() {
        let (input, expected) = line.split_once(" => ").unwrap();
        assert_eq!(recorded::answer(input), expected, "{input}");
    }
    assert_eq!(records.lines().count(), 400);
}

struct FakeBackend {
    pictures_dir: PathBuf,
    names: Option<Vec<String>>,
    holds_capabilities: bool,
    holds_replies: bool,
    rejects: bool,
    is_inhibited: Option<bool>,
    calls: Vec<Call>,
    shown: BTreeMap<u32, String>,
    last_id: u32,
    cap_questions: Vec<u64>,
    notify_answers: Vec<(u64, u32)>,
    pending_answers: BTreeMap<usize, (u64, u32)>,
    held_answers: usize,
    inhibited_answers: Vec<(u64, String, bool, Option<bool>)>,
    closed_events: Vec<u32>,
    played_sounds: Vec<String>,
    clock: Instant,
}

impl FakeBackend {
    fn new(pictures_dir: PathBuf) -> Self {
        Self {
            pictures_dir,
            names: Some(vec!["actions".into(), "body".into(), "body-markup".into(), "inline-reply".into(), "sound".into()]),
            holds_capabilities: false,
            holds_replies: false,
            rejects: false,
            is_inhibited: None,
            calls: Vec::new(),
            shown: BTreeMap::new(),
            last_id: 0,
            cap_questions: Vec::new(),
            notify_answers: Vec::new(),
            pending_answers: BTreeMap::new(),
            held_answers: 0,
            inhibited_answers: Vec::new(),
            closed_events: Vec::new(),
            played_sounds: Vec::new(),
            clock: Instant::now(),
        }
    }
}

impl Backend for FakeBackend {
    fn get_capabilities(&mut self, generation: u64) -> bool {
        self.cap_questions.push(generation);
        true
    }

    fn get_inhibited(&mut self, generation: u64, sound: String, inhibitions_cap: bool) -> bool {
        self.inhibited_answers.push((generation, sound, inhibitions_cap, self.is_inhibited));
        true
    }

    fn notify(&mut self, ticket: u64, replaces: u32, call: &Call) -> bool {
        self.calls.push(call.clone());
        let id = if self.rejects {
            0
        } else if self.shown.contains_key(&replaces) {
            replaces
        } else {
            self.last_id += 1;
            self.last_id
        };
        if id != 0 {
            self.shown.insert(id, call.summary.clone());
        }
        if self.holds_replies {
            self.pending_answers.insert(self.held_answers, (ticket, id));
            self.held_answers += 1;
        } else {
            self.notify_answers.push((ticket, id));
        }
        true
    }

    fn close(&mut self, id: u32) {
        if self.shown.remove(&id).is_some() {
            self.closed_events.push(id);
        }
    }

    fn play_sound(&mut self, sound: &str, default_sound: &str) {
        if is_file(sound) {
            self.played_sounds.push(sound.to_owned());
        } else {
            self.played_sounds.push(default_sound.to_owned());
        }
    }

    fn make_picture(&mut self, width: u32, height: u32, rgba: &[u8]) -> Option<Picture> {
        Picture::new_in(&self.pictures_dir, width, height, rgba)
    }

    fn now(&self) -> Instant {
        self.clock
    }
}

struct CenterHarness {
    _root: TestFolder,
    center: Center<FakeBackend>,
    records: HashMap<u64, (String, i64, String)>,
    completion_names: HashMap<u64, String>,
    delegate_log: Vec<String>,
    last_response_revision: Option<String>,
    results: Vec<String>,
    is_supported: bool,
    pending_tickets: Vec<u64>,
    delivered_tickets: Vec<u64>,
}

impl CenterHarness {
    fn new(holds_capabilities: bool, names: Option<Vec<String>>, is_inhibited: Option<bool>, sound_pause: Duration) -> Self {
        let root = TestFolder::new();
        let cache = PathBuf::from(root.path("cache"));
        let folder = pictures::start_in(&cache).unwrap();
        let mut backend = FakeBackend::new(folder);
        backend.holds_capabilities = holds_capabilities;
        backend.names = names;
        backend.is_inhibited = is_inhibited;
        let mut center = Center::new(backend, sound_pause);
        let _ = center.begin_connect();
        let mut harness = Self {
            _root: root,
            center,
            records: HashMap::new(),
            completion_names: HashMap::new(),
            delegate_log: Vec::new(),
            last_response_revision: None,
            results: Vec::new(),
            is_supported: true,
            pending_tickets: Vec::new(),
            delivered_tickets: Vec::new(),
        };
        harness.pump();
        harness
    }

    fn default_ready() -> Self {
        Self::new(
            false,
            Some(vec!["actions".into(), "body".into(), "body-markup".into(), "inline-reply".into(), "sound".into()]),
            None,
            Duration::ZERO,
        )
    }

    fn process(&mut self, events: Vec<Event>) {
        for event in events {
            match event {
                Event::Connecting => {}
                Event::Ready => self.is_supported = true,
                Event::Unavailable | Event::Lost => self.is_supported = false,
                Event::Completed { ticket, status } => {
                    let name = self.completion_names.remove(&ticket).unwrap_or_default();
                    let label = match status {
                        LoomNotificationStatus::Ok => "ok",
                        LoomNotificationStatus::Unavailable => "unavailable",
                        LoomNotificationStatus::Rejected => "rejected",
                        LoomNotificationStatus::Cancelled => "cancelled",
                    };
                    self.results.push(format!("{name} {label}"));
                }
                Event::Delivered(ticket) => {
                    if let Some((id, account, _)) = self.records.get(&ticket) {
                        self.delegate_log.push(format!("delivered {id}/{account}"));
                    }
                }
                Event::Opened(ticket) => {
                    if let Some((id, account, rev)) = self.records.get(&ticket) {
                        self.delegate_log.push(format!("opened {id}/{account}"));
                        self.last_response_revision = Some(rev.clone());
                    }
                }
                Event::Dismissed(ticket) => {
                    if let Some((id, account, rev)) = self.records.get(&ticket) {
                        self.delegate_log.push(format!("dismissed {id}/{account}"));
                        self.last_response_revision = Some(rev.clone());
                    }
                }
                Event::Replied(ticket, text) => {
                    if let Some((id, account, rev)) = self.records.get(&ticket) {
                        self.delegate_log.push(format!("replied {text} {id}/{account}"));
                        self.last_response_revision = Some(rev.clone());
                    }
                }
                Event::Released(ticket) => {
                    self.records.remove(&ticket);
                }
                Event::Sync { pending, delivered } => {
                    self.pending_tickets = pending;
                    self.delivered_tickets = delivered;
                }
            }
        }
    }

    fn pump(&mut self) {
        loop {
            let mut progressed = false;
            if !self.center.backend.holds_capabilities && !self.center.backend.cap_questions.is_empty() {
                let generation = self.center.backend.cap_questions.remove(0);
                let names = self.center.backend.names.clone();
                let events = self.center.on_capabilities(generation, names);
                self.process(events);
                progressed = true;
            }
            if !self.center.backend.closed_events.is_empty() {
                let closed: Vec<_> = self.center.backend.closed_events.drain(..).collect();
                for id in closed {
                    let events = self.center.on_closed(id);
                    self.process(events);
                }
                progressed = true;
            }
            if !self.center.backend.notify_answers.is_empty() {
                let answers: Vec<_> = self.center.backend.notify_answers.drain(..).collect();
                for (ticket, id) in answers {
                    let events = self.center.on_notify_reply(ticket, id);
                    self.process(events);
                }
                progressed = true;
            }
            if !self.center.backend.inhibited_answers.is_empty() {
                let inhibited: Vec<_> = self.center.backend.inhibited_answers.drain(..).collect();
                for (generation, sound, cap, value) in inhibited {
                    self.center.on_inhibited(generation, sound, cap, value);
                }
                progressed = true;
            }
            if !progressed {
                break;
            }
        }
    }

    fn post_full(
        &mut self,
        identifier: &str,
        account: i64,
        title: Option<&str>,
        body: &str,
        sound: Option<&str>,
        reply: Option<OwnedReply>,
        image: Option<RawImage>,
    ) {
        let rev = title.unwrap_or(identifier).to_owned();
        let input = PostInput {
            account: Some(account),
            identifier: identifier.into(),
            request: OwnedRequest {
                title: rev.clone(),
                subtitle: None,
                body: body.into(),
                sound: sound.map(str::to_owned),
                dismiss: None,
                reply,
            },
            image,
        };
        let (result, events) = self.center.send(input);
        if result.status == LoomNotificationStatus::Ok {
            self.records.insert(result.ticket, (identifier.into(), account, rev));
            self.completion_names.insert(result.ticket, identifier.into());
        } else {
            let label = match result.status {
                LoomNotificationStatus::Unavailable => "unavailable",
                LoomNotificationStatus::Rejected => "rejected",
                LoomNotificationStatus::Cancelled => "cancelled",
                LoomNotificationStatus::Ok => "ok",
            };
            self.results.push(format!("{identifier} {label}"));
        }
        self.process(events);
        self.pump();
    }

    fn post(&mut self, identifier: &str) {
        self.post_full(identifier, 1, None, "", None, None, None);
    }

    fn post_picture(&mut self, identifier: &str, title: Option<&str>) -> PathBuf {
        let image = RawImage { width: 1, height: 1, rgba: vec![1, 2, 3, 255] };
        self.post_full(identifier, 1, title, "", None, None, Some(image));
        let Some(Hint::Text(uri)) = self.center.backend.calls.last().and_then(|c| c.hints.get("image-path")) else {
            panic!("missing image-path");
        };
        let path = PathBuf::from(uri.strip_prefix("file://").unwrap());
        assert_eq!(fs::metadata(path.parent().unwrap()).unwrap().permissions().mode() & 0o777, 0o700);
        assert!(fs::read(&path).unwrap().starts_with(b"\x89PNG\r\n\x1a\n"));
        path
    }

    fn answer(&mut self, index: usize) {
        if let Some((ticket, id)) = self.center.backend.pending_answers.remove(&index) {
            let events = self.center.on_notify_reply(ticket, id);
            self.process(events);
            self.pump();
        }
    }

    fn answer_capabilities(&mut self, names: Option<Vec<String>>) {
        let generation = self.center.backend.cap_questions.remove(0);
        let events = self.center.on_capabilities(generation, names);
        self.process(events);
        self.pump();
    }

    fn restart(&mut self) {
        self.center.backend.shown.clear();
        self.center.backend.last_id = 0;
        let events = self.center.on_server_changed(None);
        self.process(events);
        self.pump();
    }

    fn close(&mut self, id: u32) {
        self.center.backend.close(id);
        self.pump();
    }

    fn invoke(&mut self, id: u32, action: &str) {
        let events = self.center.on_invoked(id, action);
        self.process(events);
        self.pump();
    }

    fn reply_signal(&mut self, id: u32, text: &str) {
        let events = self.center.on_replied(id, text);
        self.process(events);
        self.pump();
    }

    fn remove_pending(&mut self, ids: &[&str]) {
        let events = self.center.remove_pending(ids);
        self.process(events);
        self.pump();
    }

    fn remove_delivered(&mut self, ids: &[&str]) {
        let events = self.center.remove_delivered(ids);
        self.process(events);
        self.pump();
    }

    fn remove_shown(&mut self) {
        let events = self.center.remove_shown();
        self.process(events);
        self.pump();
    }

    fn delivered(&self) -> Vec<String> {
        self.delivered_tickets.iter().filter_map(|t| self.records.get(t).map(|(id, acc, _)| format!("{id}/{acc}"))).collect()
    }

    fn delivered_revisions(&self) -> Vec<String> {
        self.delivered_tickets.iter().filter_map(|t| self.records.get(t).map(|(_, _, rev)| rev.clone())).collect()
    }

    fn pending(&self) -> Vec<String> {
        self.pending_tickets.iter().filter_map(|t| self.records.get(t).map(|(id, acc, _)| format!("{id}/{acc}"))).collect()
    }
}

#[test]
fn pictures_of_an_earlier_run_are_deleted_and_symlinks_rejected() {
    let root = TestFolder::new();
    let cache = PathBuf::from(root.path("cache"));
    let folder = pictures::start_in(&cache).unwrap();
    let stale = folder.parent().unwrap().join(i32::MAX.to_string());
    fs::create_dir(&stale).unwrap();
    fs::write(stale.join("avatar.png"), [1]).unwrap();
    assert_eq!(pictures::start_in(&cache), Some(folder.clone()));
    assert!(!stale.exists());

    let large = vec![200u8; 200 * 100 * 4];
    let pic = Picture::new_in(&folder, 200, 100, &large).unwrap();
    let file = PathBuf::from(pic.uri().strip_prefix("file://").unwrap());
    let decoded = image::open(&file).unwrap().into_rgba8();
    assert_eq!(decoded.dimensions(), (96, 48));
    drop(pic);
    assert!(!file.exists());

    let symlink_cache = PathBuf::from(root.path("symcache"));
    fs::create_dir_all(&symlink_cache).unwrap();
    let target = PathBuf::from(root.path("target"));
    fs::create_dir_all(&target).unwrap();
    symlink(&target, symlink_cache.join("org.telegram.desktop-notifications")).unwrap();
    assert_eq!(pictures::start_in(&symlink_cache), None);
}

#[test]
fn center_post_replace_and_remove() {
    let mut h = CenterHarness::default_ready();
    let first = h.post_picture("m1", Some("one"));
    assert!(first.exists());
    let second = h.post_picture("m1", Some("two"));
    assert!(!first.exists());
    h.post("m2");
    assert_eq!(h.center.backend.calls.last().unwrap().hints.get("image-path"), None);
    assert_eq!(h.center.backend.shown, BTreeMap::from([(1, "two".into()), (2, "m2".into())]));
    assert_eq!(h.delivered(), ["m1/1", "m2/1"]);
    h.remove_delivered(&["m1", "missing"]);
    assert!(!second.exists());
    assert_eq!(h.center.backend.shown, BTreeMap::from([(2, "m2".into())]));
    assert_eq!(h.delivered(), ["m2/1"]);
    assert_eq!(h.delegate_log, ["delivered m1/1", "delivered m1/1", "delivered m2/1"]);
    assert_eq!(h.results, ["m1 ok", "m1 ok", "m2 ok"]);
}

#[test]
fn center_quitting_takes_the_notifications_away() {
    let mut h = CenterHarness::default_ready();
    let pic = h.post_picture("m1", Some("m1"));
    h.post_full("m2", 2, None, "", None, None, None);
    h.remove_shown();
    assert!(h.center.backend.shown.is_empty());
    assert!(h.delivered().is_empty());
    assert!(!pic.exists());
}

fn sounds_for(names: &[Option<&str>], server: &[&str], is_inhibited: Option<bool>, rejects: bool, pause: Duration) -> Vec<String> {
    let mut h = CenterHarness::new(false, Some(server.iter().map(|s| (*s).into()).collect()), is_inhibited, pause);
    h.center.backend.rejects = rejects;
    for (index, sound) in names.iter().enumerate() {
        h.post_full(&format!("m{index}"), 1, Some(""), "", *sound, None, None);
    }
    assert_eq!(h.center.backend.calls.len(), names.len());
    h.center.backend.played_sounds
}

#[test]
fn center_the_app_plays_the_sound_when_the_server_cannot() {
    assert_eq!(sounds_for(&[Some("default"), None, Some("/tone.ogg")], &["body"], None, false, Duration::ZERO), ["message-new-instant", "/tone.ogg"]);
    assert_eq!(sounds_for(&[Some("default")], &["body", "sound"], None, false, Duration::ZERO), Vec::<String>::new());
    assert_eq!(sounds_for(&[Some("default")], &["body"], None, true, Duration::ZERO), Vec::<String>::new());
    assert_eq!(sounds_for(&[Some("default"), Some("/tone.ogg")], &["body"], None, false, Duration::from_secs(60)), ["message-new-instant"]);
}

#[test]
fn center_several_messages_make_one_sound() {
    let played = |names: &[Option<&str>]| sounds_for(names, &["body"], None, false, Duration::from_secs(60));
    assert_eq!(played(&[Some("/first.ogg"), Some("/second.ogg"), Some("default")]), ["/first.ogg"]);
}

#[test]
fn center_a_silent_message_does_not_hold_back_the_next_sound() {
    assert_eq!(sounds_for(&[None, Some("/second.ogg")], &["body"], None, false, Duration::from_secs(60)), ["/second.ogg"]);
}

#[test]
fn center_do_not_disturb_keeps_the_app_silent() {
    for (is_inhibited, played) in [(None, vec![]), (Some(true), vec![]), (Some(false), vec!["message-new-instant".to_owned()])] {
        assert_eq!(sounds_for(&[Some("default")], &["body", "inhibitions"], is_inhibited, false, Duration::ZERO), played);
    }
    assert_eq!(sounds_for(&[Some("default")], &["body"], Some(true), false, Duration::ZERO), Vec::<String>::new());
}

#[test]
fn center_sounds_are_enabled_with_every_server() {
    for (names, expected) in [(Some(vec!["body".into()]), true), (Some(vec!["sound".into()]), true), (None, false)] {
        let h = CenterHarness::new(false, names, None, Duration::ZERO);
        assert_eq!(h.is_supported, expected);
    }
}

#[test]
fn center_a_late_answer_cannot_take_a_reused_banner_from_another_account() {
    let mut h = CenterHarness::default_ready();
    h.center.backend.holds_replies = true;
    h.post("m");
    h.close(1);
    h.center.backend.last_id = 0;
    h.post_full("m", 2, Some("new"), "", None, None, None);
    h.answer(1);
    h.answer(0);
    assert_eq!(h.delivered(), ["m/2"]);
    assert!(h.pending().is_empty());
    h.invoke(1, "default");
    assert_eq!(h.delegate_log, ["delivered m/2", "opened m/2"]);
}

#[test]
fn center_a_cancelled_post_cannot_close_a_reused_banner() {
    let mut h = CenterHarness::default_ready();
    h.center.backend.holds_replies = true;
    h.post("old");
    h.remove_pending(&["old"]);
    h.close(1);
    h.center.backend.last_id = 0;
    h.post("new");
    h.answer(1);
    h.answer(0);
    assert_eq!(h.center.backend.shown, BTreeMap::from([(1, "new".into())]));
    assert_eq!(h.delivered(), ["new/1"]);
    assert_eq!(h.results, ["old cancelled", "new ok"]);
}

#[test]
fn center_the_same_identifier_in_two_accounts_stays_separate() {
    let mut h = CenterHarness::default_ready();
    h.post_full("m1", 1, None, "", None, None, None);
    h.post_full("m1", 2, None, "", None, None, None);
    assert_eq!(h.center.backend.shown.len(), 2);
    h.invoke(2, "default");
    assert_eq!(h.delegate_log.last().map(String::as_str), Some("opened m1/2"));
    assert_eq!(h.delivered(), ["m1/1"]);
    assert_eq!(h.center.backend.shown.len(), 1);
}

#[test]
fn center_posts_wait_for_the_server_and_can_be_removed_meanwhile() {
    let mut h = CenterHarness::new(true, Some(vec!["actions".into(), "body".into()]), None, Duration::ZERO);
    h.post("m1");
    h.post("m2");
    assert_eq!(h.pending(), ["m1/1", "m2/1"]);
    h.remove_pending(&["m1"]);
    assert_eq!(h.results, ["m1 cancelled"]);
    h.answer_capabilities(Some(vec!["actions".into(), "body".into()]));
    assert_eq!(h.center.backend.shown, BTreeMap::from([(1, "m2".into())]));
    assert!(h.pending().is_empty());
    assert_eq!(h.results, ["m1 cancelled", "m2 ok"]);
}

#[test]
fn center_queued_replacement_only_submits_latest_content_for_its_account() {
    let mut h = CenterHarness::new(true, Some(vec!["actions".into(), "body".into()]), None, Duration::ZERO);
    h.post_full("m1", 1, Some("original"), "", None, None, None);
    h.post_full("m1", 2, Some("other account"), "", None, None, None);
    h.post_full("m1", 1, Some("updated"), "", None, None, None);
    assert_eq!(h.pending(), ["m1/2", "m1/1"]);
    h.answer_capabilities(Some(vec!["actions".into(), "body".into()]));
    let summaries: Vec<_> = h.center.backend.calls.iter().map(|c| c.summary.as_str()).collect();
    assert_eq!(summaries, ["other account", "updated"]);
    assert_eq!(h.results, ["m1 cancelled", "m1 ok", "m1 ok"]);
    assert_eq!(h.delivered(), ["m1/2", "m1/1"]);
}

#[test]
fn center_removal_before_the_acknowledgement_closes_the_alert() {
    let mut h = CenterHarness::default_ready();
    h.center.backend.holds_replies = true;
    let file = h.post_picture("m1", None);
    assert_eq!(h.pending(), ["m1/1"]);
    h.remove_pending(&["m1"]);
    assert!(!file.exists());
    assert_eq!(h.results, ["m1 cancelled"]);
    h.remove_pending(&["m1"]);
    h.answer(0);
    assert!(h.center.backend.shown.is_empty());
    assert!(h.delivered().is_empty() && h.pending().is_empty());
    assert!(h.delegate_log.is_empty());
    assert_eq!(h.results, ["m1 cancelled"]);
}

#[test]
fn center_removal_cancels_all_in_flight_posts_and_preserves_repost() {
    let mut h = CenterHarness::default_ready();
    h.center.backend.holds_replies = true;
    h.post_full("m1", 1, Some("first"), "", None, None, None);
    h.post_full("m1", 1, Some("second"), "", None, None, None);
    h.remove_pending(&["m1"]);
    assert_eq!(h.results, ["m1 cancelled", "m1 cancelled"]);
    h.post_full("m1", 1, Some("third"), "", None, None, None);
    h.answer(0);
    h.answer(1);
    h.answer(2);
    assert_eq!(h.results, ["m1 cancelled", "m1 cancelled", "m1 ok"]);
    assert_eq!(h.center.backend.shown, BTreeMap::from([(3, "third".into())]));
    assert_eq!(h.delivered(), ["m1/1"]);
    assert_eq!(h.delegate_log, ["delivered m1/1"]);
}

#[test]
fn center_cancelling_rejected_replacement_still_removes_the_previous_alert() {
    let mut h = CenterHarness::default_ready();
    let original = h.post_picture("m1", Some("original"));
    h.center.backend.holds_replies = true;
    h.center.backend.rejects = true;
    let refused = h.post_picture("m1", Some("replacement"));
    h.remove_delivered(&["m1"]);
    h.remove_pending(&["m1"]);
    h.answer(0);
    assert!(!original.exists());
    assert!(!refused.exists());
    assert!(h.center.backend.shown.is_empty());
    assert_eq!(h.results, ["m1 ok", "m1 cancelled"]);
    assert!(h.delivered().is_empty() && h.pending().is_empty());
}

#[test]
fn center_rejected_replacement_keeps_the_original_unless_removed() {
    let mut h = CenterHarness::default_ready();
    let original = h.post_picture("m1", Some("original"));
    h.center.backend.holds_replies = true;
    h.center.backend.rejects = true;
    let refused = h.post_picture("m1", Some("replacement"));
    h.remove_pending(&["m1"]);
    h.answer(0);
    assert!(!refused.exists());
    let rejected = h.post_picture("m1", Some("retry"));
    h.answer(1);
    assert_eq!(h.results, ["m1 ok", "m1 cancelled", "m1 rejected"]);
    assert_eq!(h.center.backend.shown, BTreeMap::from([(1, "original".into())]));
    assert_eq!(h.delivered(), ["m1/1"]);
    assert!(original.exists());
    assert!(!rejected.exists());
}

#[test]
fn center_initial_posts_keep_only_the_last_accepted_revision_in_any_reply_order() {
    let mut h = CenterHarness::default_ready();
    h.center.backend.holds_replies = true;
    for order in [[0, 1, 2], [0, 2, 1], [1, 0, 2], [1, 2, 0], [2, 0, 1], [2, 1, 0]] {
        for mask in 0..8usize {
            let start = h.center.backend.calls.len();
            let events = h.delegate_log.len();
            let accepted: Vec<usize> = (0..3).filter(|&i| mask & (1 << i) != 0).collect();
            let pictures: Vec<PathBuf> = (0..3)
                .map(|rev| {
                    h.center.backend.rejects = !accepted.contains(&rev);
                    h.post_picture("story", Some(&rev.to_string()))
                })
                .collect();
            assert!(pictures.iter().all(|path| path.exists()));
            let winner = accepted.last().map(ToString::to_string);
            assert_eq!(h.center.backend.shown.len(), accepted.len());
            for step in order {
                h.answer(start + step);
            }
            assert!(h.pending().is_empty());
            let expected_results: Vec<String> = order.iter().map(|i| if accepted.contains(i) { "story ok".into() } else { "story rejected".into() }).collect();
            assert_eq!(&h.results[start..], expected_results.as_slice());
            assert_eq!(h.center.backend.shown.len(), usize::from(winner.is_some()));
            assert_eq!(h.delegate_log.len(), events + usize::from(winner.is_some()));
            assert_eq!(h.delivered_revisions(), winner.iter().cloned().collect::<Vec<_>>());
            for (index, file) in pictures.iter().enumerate() {
                assert_eq!(file.exists(), winner.as_deref() == Some(index.to_string().as_str()));
            }
            if let Some(winner) = winner {
                let id = *h.center.backend.shown.keys().next().unwrap();
                assert_eq!(h.center.backend.shown[&id], winner);
                h.invoke(id, "default");
                assert_eq!(h.delegate_log.last().map(String::as_str), Some("opened story/1"));
                assert_eq!(h.last_response_revision.as_deref(), Some(winner.as_str()));
            }
            assert!(h.center.backend.shown.is_empty());
            assert!(pictures.iter().all(|path| !path.exists()));
        }
    }
}

#[test]
fn center_newer_success_releases_the_picture_of_an_unanswered_post_immediately() {
    let mut h = CenterHarness::default_ready();
    h.center.backend.holds_replies = true;
    let first = h.post_picture("m", None);
    assert!(first.exists());
    let second = h.post_picture("m", Some("second"));
    h.center.backend.rejects = true;
    h.post_full("m", 1, Some("third"), "", None, None, None);
    h.answer(1);
    assert!(!first.exists());
    assert!(h.center.sent.get(&1).and_then(|post| post.image.as_ref()).is_none());
    assert!(second.exists());
    h.close(2);
    assert!(!second.exists());
    h.answer(2);
    h.answer(0);
    assert!(h.center.backend.shown.is_empty());
    assert!(h.delivered().is_empty());
    assert_eq!(h.results, ["m ok", "m rejected", "m ok"]);
    assert_eq!(h.delegate_log, ["delivered m/1"]);
}

#[test]
fn center_early_reply_to_first_post_survives_rejected_update_and_close() {
    let mut h = CenterHarness::default_ready();
    let reply = OwnedReply { title: "Reply".into(), placeholder: "Message".into(), submit: "Send".into() };
    h.center.backend.holds_replies = true;
    h.post_full("m", 1, Some("first"), "", None, Some(reply), None);
    h.post_full("m", 2, None, "", None, None, None);
    h.center.backend.rejects = true;
    h.post_full("m", 1, Some("second"), "", None, None, None);
    h.answer(0);
    h.reply_signal(1, "yes");
    h.close(1);
    assert!(h.delegate_log.is_empty());
    h.answer(2);
    h.answer(1);
    assert_eq!(h.delegate_log, ["delivered m/1", "replied yes m/1", "delivered m/2"]);
    assert_eq!(h.last_response_revision.as_deref(), Some("first"));
    assert_eq!(h.delivered(), ["m/2"]);
    assert_eq!(h.center.backend.shown, BTreeMap::from([(2, "m".into())]));
}

#[test]
fn center_cancelling_an_initial_burst_discards_its_accepted_banner_and_early_action() {
    let mut h = CenterHarness::default_ready();
    h.center.backend.holds_replies = true;
    let first = h.post_picture("m", Some("first"));
    h.post_full("m", 1, Some("second"), "", None, None, None);
    h.invoke(1, "default");
    h.answer(0);
    h.remove_pending(&["m"]);
    assert!(!first.exists());
    assert_eq!(h.center.backend.shown, BTreeMap::from([(2, "second".into())]));
    h.post_full("m", 1, Some("repost"), "", None, None, None);
    h.answer(2);
    h.answer(1);
    assert_eq!(h.center.backend.shown, BTreeMap::from([(3, "repost".into())]));
    assert_eq!(h.delegate_log, ["delivered m/1"]);
    assert_eq!(h.results, ["m ok", "m cancelled", "m ok"]);
}

#[test]
fn center_restart_retries_only_the_last_unanswered_post_of_a_burst() {
    let mut h = CenterHarness::default_ready();
    h.center.backend.holds_replies = true;
    let first = h.post_picture("m", Some("first"));
    let second = h.post_picture("m", Some("second"));
    h.post_full("m", 1, Some("third"), "", None, None, None);
    h.answer(0);
    h.center.backend.holds_replies = false;
    h.restart();
    h.answer(1);
    assert!(!first.exists());
    assert!(!second.exists());
    assert_eq!(h.center.backend.shown, BTreeMap::from([(1, "third".into())]));
    assert_eq!(h.results, ["m ok", "m cancelled", "m ok"]);
    assert_eq!(h.delegate_log, ["delivered m/1"]);
}

#[test]
fn center_rejected_edit_keeps_last_accepted_replacement_in_either_reply_order() {
    let mut h = CenterHarness::default_ready();
    for (index, order) in [[0, 1], [3, 2]].into_iter().enumerate() {
        let id = (index + 1) as u32;
        h.center.backend.holds_replies = false;
        h.center.backend.rejects = false;
        let original = h.post_picture("m", Some("original"));
        h.center.backend.holds_replies = true;
        let accepted = h.post_picture("m", Some("accepted"));
        h.center.backend.rejects = true;
        let refused = h.post_picture("m", Some("refused"));
        assert!(accepted.exists());
        for step in order {
            h.answer(step);
        }
        assert_eq!(h.center.backend.shown, BTreeMap::from([(id, "accepted".into())]));
        assert!(h.pending().is_empty());
        assert_eq!(h.delivered_revisions(), ["accepted"]);
        assert!(!original.exists());
        assert!(!refused.exists());
        assert!(accepted.exists());
        h.invoke(id, "default");
        assert_eq!(h.delegate_log.last().map(String::as_str), Some("opened m/1"));
        assert!(!accepted.exists());
        assert!(h.center.backend.shown.is_empty());
    }
}

#[test]
fn center_late_replacement_does_not_roll_back_a_newer_success() {
    let mut h = CenterHarness::default_ready();
    h.post("m");
    h.center.backend.holds_replies = true;
    let older = h.post_picture("m", Some("older"));
    let newer = h.post_picture("m", Some("newer"));
    h.answer(1);
    assert!(!older.exists());
    h.answer(0);
    assert_eq!(h.center.backend.shown, BTreeMap::from([(1, "newer".into())]));
    assert_eq!(h.delivered_revisions(), ["newer"]);
    assert!(!older.exists());
    assert!(newer.exists());
}

#[test]
fn center_accepted_edit_releases_older_pictures_while_another_edit_is_pending() {
    let mut h = CenterHarness::default_ready();
    h.post("m");
    h.post("other");
    h.center.backend.holds_replies = true;
    let first = h.post_picture("m", None);
    let older = h.post_picture("m", Some("older"));
    let other = h.post_picture("other", Some("separate"));
    let accepted = h.post_picture("m", Some("accepted"));
    h.center.backend.rejects = true;
    h.post("m");
    h.post("other");
    assert!(first.exists());
    h.answer(3);
    assert!(!first.exists());
    assert!(!older.exists());
    assert!(other.exists());
    for step in [5, 4, 2, 1, 0] {
        h.answer(step);
    }
    assert_eq!(h.center.backend.shown, BTreeMap::from([(1, "accepted".into()), (2, "separate".into())]));
    assert!(accepted.exists());
    assert!(other.exists());
    assert_eq!(h.results, ["m ok", "other ok", "m ok", "other rejected", "m rejected", "other ok", "m ok", "m ok"]);
}

#[test]
fn center_removal_before_rejection_does_not_complete_twice() {
    let mut h = CenterHarness::default_ready();
    h.center.backend.holds_replies = true;
    h.center.backend.rejects = true;
    h.post("m1");
    h.remove_pending(&["m1"]);
    h.answer(0);
    assert_eq!(h.results, ["m1 cancelled"]);
    assert!(h.delivered().is_empty() && h.pending().is_empty());
}

#[test]
fn center_acknowledgements_out_of_order_leave_one_alert() {
    let mut h = CenterHarness::default_ready();
    h.center.backend.holds_replies = true;
    h.post_full("m1", 1, Some("one"), "", None, None, None);
    h.post_full("m1", 1, Some("two"), "", None, None, None);
    h.answer(1);
    h.answer(0);
    assert_eq!(h.center.backend.shown, BTreeMap::from([(2, "two".into())]));
    assert_eq!(h.delivered(), ["m1/1"]);
    assert_eq!(h.delegate_log, ["delivered m1/1"]);
}

#[test]
fn center_restart_forgets_old_alerts_and_posts_unanswered_ones_for_the_new_server() {
    let mut h = CenterHarness::default_ready();
    let file = h.post_picture("old", None);
    h.center.backend.holds_replies = true;
    h.post_full("new", 1, None, "1 < 2", None, None, None);
    assert_eq!(h.center.backend.calls.last().unwrap().body, "1 &lt; 2");
    h.center.backend.holds_replies = false;
    h.center.backend.names = Some(vec!["body".into()]);
    h.restart();
    assert!(!file.exists());
    assert_eq!(h.center.backend.calls.last().unwrap().body, "1 < 2");
    assert!(h.center.backend.calls.last().unwrap().actions.is_empty());
    assert_eq!(h.center.backend.shown, BTreeMap::from([(1, "new".into())]));
    assert_eq!(h.delivered(), ["new/1"]);
    assert!(h.pending().is_empty());
    h.answer(0);
    assert_eq!(h.results, ["old ok", "new ok"]);
    assert_eq!(h.delivered(), ["new/1"]);
}

#[test]
fn center_restart_cancels_removed_posts_and_ignores_the_old_servers_capabilities() {
    let mut h = CenterHarness::default_ready();
    h.center.backend.holds_replies = true;
    h.post("m1");
    h.remove_pending(&["m1"]);
    h.center.backend.holds_capabilities = true;
    h.restart();
    assert_eq!(h.results, ["m1 cancelled"]);
    h.restart();
    h.answer_capabilities(Some(vec!["sound".into()]));
    assert!(matches!(h.center.server, Server::Connecting { .. }));
    h.answer_capabilities(Some(vec!["body".into()]));
    assert!(matches!(h.center.server, Server::Ready(_)));
    h.post("m2");
    assert_eq!(h.center.backend.calls.last().unwrap().hints.get("suppress-sound"), None);
}

#[test]
fn center_no_server_is_reported_and_recovers() {
    let mut h = CenterHarness::new(false, None, None, Duration::ZERO);
    h.post("m1");
    assert_eq!(h.results, ["m1 unavailable"]);
    assert!(!h.is_supported);
    h.center.backend.names = Some(vec!["body".into(), "sound".into()]);
    h.restart();
    assert!(h.is_supported);
    h.post_full("m2", 1, None, "", None, None, Some(RawImage { width: 0, height: 1, rgba: vec![] }));
    assert_eq!(h.center.backend.calls.last().unwrap().hints.get("image-path"), None);
    assert_eq!(h.delivered(), ["m2/1"]);
}

#[test]
fn center_a_rejected_post_leaves_no_record() {
    let mut h = CenterHarness::default_ready();
    h.center.backend.rejects = true;
    h.post("m1");
    assert_eq!(h.results, ["m1 rejected"]);
    assert!(h.delivered().is_empty() && h.pending().is_empty());
    assert!(h.delegate_log.is_empty());
}

#[test]
fn center_category_decides_whether_reply_is_offered() {
    let mut h = CenterHarness::default_ready();
    let reply = OwnedReply { title: "Reply".into(), placeholder: "Message".into(), submit: "Send".into() };
    h.post_full("m1", 1, None, "", None, Some(reply.clone()), None);
    h.post("m2");
    let offered: Vec<bool> = h.center.backend.calls.iter().map(|c| c.offers(Action::Reply)).collect();
    assert_eq!(offered, [true, false]);
    h.reply_signal(2, "no");
    h.reply_signal(1, "yes");
    h.reply_signal(1, "again");
    assert_eq!(h.delegate_log.last().map(String::as_str), Some("replied yes m1/1"));
    assert_eq!(h.delivered(), ["m2/1"]);
    h.center.backend.names = Some(vec!["actions".into()]);
    h.restart();
    h.post_full("m3", 1, None, "", None, Some(reply), None);
    assert!(!h.center.backend.calls.last().unwrap().offers(Action::Reply));
}

#[test]
fn center_early_reply_survives_close_and_out_of_order_acknowledgements() {
    let mut h = CenterHarness::default_ready();
    let reply = OwnedReply { title: "Reply".into(), placeholder: "Message".into(), submit: "Send".into() };
    h.center.backend.holds_replies = true;
    h.post_full("m", 1, None, "", None, Some(reply.clone()), None);
    h.post_full("m", 2, None, "", None, Some(reply), None);
    h.reply_signal(2, " \n");
    h.reply_signal(2, " yes ");
    h.invoke(2, "default");
    h.close(2);
    h.invoke(1, "default");
    assert!(h.delegate_log.is_empty());
    h.answer(1);
    h.answer(0);
    assert_eq!(h.delegate_log, ["delivered m/2", "replied  yes  m/2", "delivered m/1", "opened m/1"]);
    assert_eq!(h.results, ["m ok", "m ok"]);
    assert!(h.center.backend.shown.is_empty());
    assert!(h.delivered().is_empty());
}

#[test]
fn center_action_during_replacement_cannot_be_repeated_after_acknowledgement() {
    let mut h = CenterHarness::default_ready();
    h.post("m");
    h.center.backend.holds_replies = true;
    h.post_full("m", 1, Some("edited"), "", None, None, None);
    h.invoke(1, "default");
    h.answer(0);
    assert!(h.delivered().is_empty());
    assert!(h.center.backend.shown.is_empty());
    h.invoke(1, "default");
    assert_eq!(h.delegate_log.iter().filter(|entry| entry.as_str() == "opened m/1").count(), 1);
}

#[test]
fn center_an_alert_closed_by_the_user_leaves_no_record() {
    let mut h = CenterHarness::default_ready();
    let file = h.post_picture("m1", None);
    let events = h.center.on_closed(1);
    h.process(events);
    assert!(!file.exists());
    assert!(h.delivered().is_empty());
    assert_eq!(h.delegate_log, ["delivered m1/1"]);
}

#[test]
fn center_closing_a_replacement_before_its_acknowledgement_keeps_it_closed() {
    let mut h = CenterHarness::default_ready();
    h.post("m1");
    h.center.backend.holds_replies = true;
    h.post_full("m1", 1, Some("updated"), "", None, None, None);
    assert_eq!(h.center.backend.shown, BTreeMap::from([(1, "updated".into())]));
    h.close(1);
    h.answer(0);
    assert!(h.delivered().is_empty() && h.pending().is_empty());
    h.invoke(1, "default");
    assert_eq!(h.delegate_log, ["delivered m1/1", "delivered m1/1"]);
}

#[test]
fn center_stale_acknowledgement_cannot_reopen_a_closed_replacement() {
    let mut h = CenterHarness::default_ready();
    h.post("m1");
    h.center.backend.holds_replies = true;
    h.post_full("m1", 1, Some("second"), "", None, None, None);
    h.post_full("m1", 1, Some("third"), "", None, None, None);
    h.close(1);
    h.answer(0);
    h.answer(1);
    assert!(h.delivered().is_empty() && h.pending().is_empty());
}

#[test]
fn concurrent_posts_each_complete_once() {
    let _one = ONE_BUS.lock().unwrap();
    let (daemon, address) = bus::testing::daemon();
    let (service, calls) = server(&address);
    let (receive, events) = told();
    let connection = connect(bus::testing::client(&address), receive).unwrap();
    service.reply(&next(&calls, "GetCapabilities").header(), &vec!["actions", "body"]).unwrap();
    wait_for(&events, |event| matches!(event, Event::Ready));

    let responder = thread::spawn(move || {
        let mut next_id = 0u32;
        for _ in 0..20 {
            let message = next(&calls, "Notify");
            next_id += 1;
            service.reply(&message.header(), &next_id).unwrap();
        }
    });

    thread::scope(|scope| {
        for index in 0..20 {
            scope.spawn(move || {
                let id = format!("concurrent-{index}");
                let result = show(connection, &id);
                assert_eq!(result.status, LoomNotificationStatus::Ok);
                assert_ne!(result.ticket, 0);
            });
        }
    });
    responder.join().unwrap();

    let mut completed = BTreeSet::new();
    let deadline = Instant::now() + bus::PATIENCE * 2;
    while completed.len() < 20 && Instant::now() < deadline {
        if let Ok((_, Event::Completed { ticket, status })) = events.recv_timeout(Duration::from_millis(100)) {
            assert_eq!(status, LoomNotificationStatus::Ok);
            assert!(completed.insert(ticket));
        }
    }
    assert_eq!(completed.len(), 20);
    disconnect(daemon);
}

#[test]
fn decode_post_drops_invalid_or_oversized_images_without_failing_post() {
    let (mut post, text) = pack_post(Some(7), "m1", "Title", None, "Body", None, None, None);
    let valid_rgba = vec![255u8; 2 * 2 * 4];
    post.image_width = 2;
    post.image_height = 2;
    let valid = decode_post(&post, &text, &valid_rgba).unwrap();
    assert_eq!(valid.image, Some(RawImage { width: 2, height: 2, rgba: valid_rgba.clone() }));

    let invalid_cases = [
        (0u32, 2u32, valid_rgba.as_slice()),
        (2, 0, valid_rgba.as_slice()),
        (2, 2, &valid_rgba[..12]),
        (2, 2, &[0u8; 20]),
        (u32::MAX, u32::MAX, valid_rgba.as_slice()),
        (4096, 1025, valid_rgba.as_slice()),
    ];
    for (width, height, rgba) in invalid_cases {
        post.image_width = width;
        post.image_height = height;
        let decoded = decode_post(&post, &text, rgba).unwrap();
        assert_eq!(decoded.identifier, "m1");
        assert_eq!(decoded.image, None, "{width}x{height} len={}", rgba.len());
    }

    let wide_rgba = vec![0u8; 4097 * 4];
    post.image_width = 4097;
    post.image_height = 1;
    let wide = decode_post(&post, &text, &wide_rgba).unwrap();
    assert_eq!(wide.image, None);
    assert!(!pictures::is_valid(4096, 1025, 4096 * 1025 * 4));
    assert!(pictures::is_valid(2048, 2048, 2048 * 2048 * 4));
}
