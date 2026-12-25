use super::{Changes, Clipboard, Contents, FORMAT_LIMIT, PATIENCE, TRANSFER_TIME, locked};
use crate::desktop::selection::{self, Answers, Owned};
use std::{
    sync::{Arc, Mutex, mpsc},
    thread,
    time::{Duration, Instant},
};
use x11rb::{
    CURRENT_TIME, NONE,
    connection::Connection as _,
    errors::ReplyError,
    protocol::{
        Event,
        xfixes::{ConnectionExt as _, SelectionEventMask},
        xproto::{Atom, AtomEnum, ConnectionExt as _, Property, Window},
    },
    rust_connection::RustConnection,
};

x11rb::atom_manager! {
    Atoms: AtomsCookie {
        CLIPBOARD,
        INCR,
        LOOM_PASTEBOARD,
        TARGETS,
    }
}

#[derive(Default)]
struct Selection {
    own: Option<Owned>,
    foreign: Vec<String>,
}

struct Peer {
    connection: RustConnection,
    window: Window,
    atoms: Atoms,
}

struct Desktop {
    peer: Peer,
    selection: Mutex<Selection>,
}

impl Peer {
    fn connect() -> Option<Self> {
        let (connection, window) = selection::connect()?;
        let atoms = Atoms::new(&connection).ok()?.reply().ok()?;
        Some(Self { connection, window, atoms })
    }

    fn wait<T>(&self, end: Instant, wanted: impl Fn(Event) -> Option<T>) -> Option<T> {
        let deadline = end.min(Instant::now() + PATIENCE);
        while Instant::now() < deadline {
            match self.connection.poll_for_event().ok()? {
                Some(event) => {
                    if let Some(found) = wanted(event) {
                        return Some(found);
                    }
                }
                None => thread::sleep(Duration::from_millis(1)),
            }
        }
        None
    }

    fn fetch(&self, target: Atom, limit: usize, time: Duration) -> Option<Vec<u8>> {
        let end = Instant::now() + time;
        let (connection, property) = (&self.connection, self.atoms.LOOM_PASTEBOARD);
        connection.convert_selection(self.window, self.atoms.CLIPBOARD, target, property, CURRENT_TIME).ok()?.check().ok()?;
        let answered = self.wait(end, |event| match event {
            Event::SelectionNotify(e) if e.target == target => Some(e.property),
            _ => None,
        })?;
        if answered == NONE {
            return None;
        }
        let take = || connection.get_property(true, self.window, property, AtomEnum::ANY, 0, u32::MAX / 4).ok()?.reply().ok();
        let found = connection.get_property(false, self.window, property, AtomEnum::ANY, 0, 0).ok()?.reply().ok()?;
        if found.type_ != self.atoms.INCR {
            return if found.bytes_after as usize <= limit { Some(take()?.value) } else { None };
        }
        take()?;
        let mut received = Vec::new();
        loop {
            self.wait(end, |event| match event {
                Event::PropertyNotify(e) if e.atom == property && e.state == Property::NEW_VALUE => Some(()),
                _ => None,
            })?;
            let chunk = take()?.value;
            if Instant::now() >= end {
                return None;
            }
            if chunk.is_empty() {
                return Some(received);
            }
            if received.len() + chunk.len() > limit {
                return None;
            }
            received.extend(chunk);
        }
    }

    fn formats(&self) -> Option<Vec<String>> {
        let targets = self.fetch(self.atoms.TARGETS, FORMAT_LIMIT * 4, TRANSFER_TIME)?;
        let atoms = targets.as_chunks::<4>().0.iter().map(|bytes| u32::from_ne_bytes(*bytes));
        let names: Vec<_> = atoms.map(|atom| self.connection.get_atom_name(atom)).collect::<Result<_, _>>().ok()?;
        Some(names.into_iter().filter_map(|name| String::from_utf8(name.reply().ok()?.name).ok()).collect())
    }
}

impl Desktop {
    fn owner(&self) -> Result<Window, ReplyError> {
        Ok(self.peer.connection.get_selection_owner(self.peer.atoms.CLIPBOARD)?.reply()?.owner)
    }

    fn changed(&self, changes: Changes) -> Result<(), ReplyError> {
        let owner = self.owner()?;
        if owner == self.peer.window {
            return Ok(());
        }
        let formats = if owner == NONE { Vec::new() } else { Peer::connect().and_then(|peer| peer.formats()).unwrap_or_default() };
        let mut selection = locked(&self.selection);
        if self.owner()? != owner {
            return Ok(());
        }
        let lost = selection.own.take().is_some();
        let had = !std::mem::replace(&mut selection.foreign, formats.clone()).is_empty();
        drop(selection);
        if lost || had || owner != NONE {
            changes.publish(&formats);
        }
        Ok(())
    }

    fn follow(&self, mut answers: Answers, refresh: mpsc::SyncSender<()>) {
        let connection = &self.peer.connection;
        while let Ok(event) = connection.wait_for_event() {
            let _ = match event {
                Event::XfixesSelectionNotify(e) => {
                    if e.owner == self.peer.window {
                        if let Some(own) = locked(&self.selection).own.as_mut() {
                            own.time = e.selection_timestamp;
                        }
                    } else {
                        let _ = refresh.try_send(());
                    }
                    Ok(())
                }
                Event::SelectionRequest(e) => {
                    let selection = locked(&self.selection);
                    answers.answer(connection, selection.own.as_ref().filter(|_| e.selection == self.peer.atoms.CLIPBOARD), &e)
                }
                Event::PropertyNotify(e) if e.state == Property::DELETE => answers.proceed(connection, &e),
                Event::DestroyNotify(e) => {
                    answers.forget(e.window);
                    Ok(())
                }
                _ => Ok(()),
            };
        }
    }

    fn take(&self, contents: Contents) -> Result<bool, ReplyError> {
        let (connection, window) = (&self.peer.connection, self.peer.window);
        let names: Vec<_> = contents.iter().map(|(name, _)| connection.intern_atom(false, name.as_bytes())).collect::<Result<_, _>>()?;
        let targets: Vec<Atom> = names.into_iter().map(|name| name.reply().map(|reply| reply.atom)).collect::<Result<_, _>>()?;
        let contents: Vec<_> = targets.into_iter().zip(contents).map(|(target, (_, data))| (target, data)).collect();
        let mut selection = locked(&self.selection);
        let owner = if contents.is_empty() { NONE } else { window };
        connection.set_selection_owner(owner, self.peer.atoms.CLIPBOARD, CURRENT_TIME)?.check()?;
        let accepted = self.owner()? == owner;
        if accepted {
            *selection = Selection { own: (owner == window).then_some(Owned { contents, time: CURRENT_TIME }), foreign: Vec::new() };
        }
        Ok(accepted)
    }
}

struct Shared(Arc<Desktop>);

impl Clipboard for Shared {
    fn formats(&self) -> Vec<String> {
        locked(&self.0.selection).foreign.clone()
    }

    fn read(&self, format: &str, limit: usize) -> Option<Vec<u8>> {
        let peer = Peer::connect()?;
        let target = peer.connection.intern_atom(true, format.as_bytes()).ok()?.reply().ok()?.atom;
        if target == NONE { None } else { peer.fetch(target, limit, TRANSFER_TIME) }
    }

    fn offer(&self, contents: Contents) -> bool {
        self.0.take(contents).unwrap_or(false)
    }
}

pub fn connect(changes: Changes) -> Option<Box<dyn Clipboard>> {
    let peer = Peer::connect()?;
    peer.connection.xfixes_query_version(5, 0).ok()?.reply().ok()?;
    let events = SelectionEventMask::SET_SELECTION_OWNER | SelectionEventMask::SELECTION_WINDOW_DESTROY | SelectionEventMask::SELECTION_CLIENT_CLOSE;
    peer.connection.xfixes_select_selection_input(peer.window, peer.atoms.CLIPBOARD, events).ok()?.check().ok()?;
    let answers = Answers::new(&peer.connection)?;
    let desktop = Desktop { peer, selection: Mutex::default() };
    if desktop.owner().ok()? != NONE {
        locked(&desktop.selection).foreign = Peer::connect()?.formats().unwrap_or_default();
    }
    let desktop = Arc::new(desktop);
    let (refresh, requests) = mpsc::sync_channel(1);
    let observer = Arc::clone(&desktop);
    thread::Builder::new().name("loom-pasteboard-formats".into()).spawn(move || {
        while requests.recv().is_ok() {
            let _ = observer.changed(changes);
        }
    }).ok()?;
    let follower = Arc::clone(&desktop);
    thread::Builder::new().name("loom-pasteboard".into()).spawn(move || follower.follow(answers, refresh)).ok()?;
    Some(Box::new(Shared(desktop)))
}

#[cfg(test)]
mod tests {
    use super::Peer;
    use std::{env, thread, time::Duration};
    use x11rb::{
        CURRENT_TIME,
        connection::Connection as _,
        protocol::{
            Event,
            xproto::{
                Atom, AtomEnum, ChangeWindowAttributesAux, ConnectionExt as _, EventMask, PropMode, Property, SELECTION_NOTIFY_EVENT,
                SelectionNotifyEvent,
            },
        },
        wrapper::ConnectionExt as _,
    };

    /// Owns the clipboard and sends `chunks` pieces of four bytes, 10 ms apart.
    fn own(chunks: usize) -> Atom {
        let owner = Peer::connect().unwrap();
        let text = owner.connection.intern_atom(false, b"UTF8_STRING").unwrap().reply().unwrap().atom;
        owner.connection.set_selection_owner(owner.window, owner.atoms.CLIPBOARD, CURRENT_TIME).unwrap().check().unwrap();
        thread::spawn(move || {
            let connection = &owner.connection;
            let mut sent = 0;
            while let Ok(event) = connection.wait_for_event() {
                match event {
                    Event::SelectionRequest(asked) => {
                        let events = ChangeWindowAttributesAux::new().event_mask(EventMask::PROPERTY_CHANGE);
                        connection.change_window_attributes(asked.requestor, &events).unwrap();
                        connection.change_property32(PropMode::REPLACE, asked.requestor, asked.property, owner.atoms.INCR, &[4]).unwrap();
                        let answer = SelectionNotifyEvent {
                            response_type: SELECTION_NOTIFY_EVENT,
                            sequence: 0,
                            time: asked.time,
                            requestor: asked.requestor,
                            selection: asked.selection,
                            target: asked.target,
                            property: asked.property,
                        };
                        connection.send_event(false, asked.requestor, EventMask::NO_EVENT, answer).unwrap();
                    }
                    Event::PropertyNotify(event) if event.state == Property::DELETE => {
                        thread::sleep(Duration::from_millis(10));
                        let piece: &[u8] = if sent < chunks { b"text" } else { b"" };
                        sent += 1;
                        let kind = u32::from(AtomEnum::STRING);
                        if connection.change_property8(PropMode::REPLACE, event.window, event.atom, kind, piece).unwrap().check().is_err() {
                            return;
                        }
                    }
                    Event::SelectionClear(_) => return,
                    _ => continue,
                }
                connection.flush().unwrap();
            }
        });
        text
    }

    #[test]
    #[ignore = "requires a private X11 server and GPUI_TEST_ISOLATED_DISPLAY=$DISPLAY"]
    fn a_slow_transfer_arrives_and_an_endless_one_is_given_up() {
        assert_eq!(env::var("GPUI_TEST_ISOLATED_DISPLAY").unwrap(), env::var("DISPLAY").unwrap());
        let text = own(3);
        let taken = Peer::connect().unwrap().fetch(text, 64, Duration::from_secs(20));
        assert_eq!(taken.as_deref(), Some(&b"texttexttext"[..]));
        let text = own(500);
        assert_eq!(Peer::connect().unwrap().fetch(text, 1 << 20, Duration::from_millis(200)), None);
    }
}
