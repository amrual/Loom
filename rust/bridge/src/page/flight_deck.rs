use super::{
    Input, LivePage, PageHandle, Reason,
    flights::{rect, stand_in_images, visit_images},
    frame::Writer,
    input::{integer, list, number, packet, text},
};
use crate::{LoomBridgeAnswer, bytes, find, keep};
use loom_runtime::{
    display::Affine,
    identity::InstanceId,
    page::{
        Page, Snapshot,
        flights::{FlightDrop, FlightLaunch, FlightSpot, Flights, StandIn, WindowFlight, ghost_name, parse_ghost_serial, union},
    },
};
use std::{collections::HashSet, sync::{Arc, Mutex}};

#[derive(Default)]
pub(super) struct FlightDeck(Mutex<Flights>);

pub(super) fn open() -> LoomBridgeAnswer {
    keep(|_| 0, || Some(FlightDeck::default()))
}

impl FlightDeck {
    pub(super) fn find(id: Input<'_>) -> Option<Arc<Self>> {
        find(integer(id)?)
    }

    pub(super) fn with<T>(&self, work: impl FnOnce(&mut Flights) -> Option<T>) -> Option<T> {
        work(&mut *self.0.try_lock().ok()?)
    }

    pub(super) fn ask(&self, data: &[u8], work: fn(&mut Flights, &[Input<'_>], &mut Writer) -> Option<()>) -> LoomBridgeAnswer {
        let Ok(mut flights) = self.0.try_lock() else { return Reason::Busy.refused() };
        let mut out = Writer(Vec::new());
        match packet(data, |root| work(&mut flights, list(root)?, &mut out)) {
            Some(()) => bytes(|| Some(out.0)),
            None => Reason::Invalid.refused(),
        }
    }
}

pub(super) fn command(flights: &mut Flights, request: &[Input<'_>], out: &mut Writer) -> Option<()> {
    match *request {
        [Input::Text("launch"), now, window, Input::Text(id), frame, radius, timeout, Input::Bool(snapshot), Input::Bool(parked), source, Input::List(pages)] => {
            let window = integer(window)?;
            let source = match source {
                Input::Null => None,
                Input::Int(id) => Some(id as u64),
                _ => return None,
            };
            let launch = FlightLaunch {
                id: id.to_owned(),
                frame: rect(frame)?,
                corner_radius: number(radius)?,
                picture: None,
                snapshot_frame: None,
                anchors: Vec::new(),
                parks: false,
                timeout: number(timeout)?,
                drop: FlightDrop::default(),
            };
            let wait = launch.wait();
            let host = WindowFlight { window, snapshot, parked, source };
            let serial = flights.register(launch, None, number(now).filter(|n| n.is_finite())?, Some(host));
            remember(flights, serial, pages);
            out.u64(serial)?;
            out.floats(&[wait])?;
            return out.string(&ghost_name(serial));
        }
        [Input::Text("cancel"), serial, target] => {
            let target = match target {
                Input::Null => None,
                Input::Int(id) => Some(InstanceId(id as u64)),
                _ => return None,
            };
            return out.byte(flights.finish_in_window(integer(serial)?, target)?.into());
        }
        [Input::Text("launch"), now, ref launch @ ..] => {
            let serial = start(flights, number(now)?, launch)?;
            out.u64(serial)?;
        }
        [Input::Text("picture"), serial, picture] => {
            flights.give_picture(integer(serial)?, integer(picture)?);
        }
        [Input::Text("cancel"), Input::Text(id), Input::Bool(lands), time] => {
            let time = if matches!(time, Input::Null) { None } else { Some(number(time)?) };
            if lands {
                flights.cancel(id, time);
            } else {
                flights.cancel_pending(id, time);
            }
        }
        [Input::Text("end")] => flights.end(),
        [Input::Text("step"), now, Input::List(pages)] => {
            let shown: Vec<_> = pages.iter().filter_map(|&page| page_of(page, |page| Some(page.id()))).collect();
            out.byte(flights.step(number(now)?, &shown).into())?;
        }
        _ => return None,
    }
    summary(flights, out)
}

pub(super) fn answer(flights: &mut Flights, request: &[Input<'_>], out: &mut Writer) -> Option<()> {
    match *request {
        [Input::Text("summary")] => summary(flights, out),
        [Input::Text(phase @ ("pending" | "landing")), window, Input::Text(id)] => {
            let window: u64 = integer(window)?;
            let matches = if phase == "pending" {
                flights.pending().iter().any(|e| e.host.is_some_and(|h| h.window == window) && e.launch.id == id)
            } else {
                flights.landings().iter().any(|e| e.host.is_some_and(|h| h.window == window) && e.id == id)
            };
            out.byte(matches.into())
        }
        [Input::Text("parked"), Input::Text("window"), window] => {
            let window: u64 = integer(window)?;
            let waiting = flights.pending().iter().any(|e| e.host.is_some_and(|h| h.window == window && h.parked));
            out.byte((waiting || flights.landings().iter().any(|e| e.host.is_some_and(|h| h.window == window))).into())
        }
        [Input::Text("picture"), Input::Text("window"), Input::Text(name)] => {
            let serial = parse_ghost_serial(name)?;
            flights.window_flight(serial).filter(|h| h.snapshot)?;
            out.u64(serial)
        }
        [Input::Text("pending"), Input::Text(id)] => out.byte(flights.is_pending(id).into()),
        [Input::Text("landing"), Input::Text(id)] => out.byte(flights.is_landing(id).into()),
        [Input::Text("picture"), Input::Text(name)] => out.u32(flights.ghost_picture(name).unwrap_or(0)),
        [Input::Text("parked"), now] => {
            let now = number(now)?;
            for parked in flights.parked() {
                let (frame, drop) = (parked.frame, parked.drop);
                out.u32(parked.picture)?;
                out.floats(&[frame.x, frame.y, frame.width, frame.height, parked.corner_radius])?;
                out.floats(&[drop.scale, drop.duration, drop.fade_duration, parked.dropped_at.map_or(0., |start| now - start)])?;
                out.byte(drop.spring.into())?;
                out.byte(parked.dropped_at.is_some().into())?;
            }
            Some(())
        }
        _ => None,
    }
}

fn start(flights: &mut Flights, now: f64, launch: &[Input<'_>]) -> Option<u64> {
    let &[
        Input::Text(id),
        frame,
        radius,
        snapshot,
        Input::List(anchors),
        Input::Bool(parks),
        timeout,
        drop,
        picture,
        concealed,
        Input::List(pages),
    ] = launch
    else {
        return None;
    };
    let &[scale, duration, fade, Input::Bool(spring)] = list(drop)? else { return None };
    let launch = FlightLaunch {
        id: id.to_owned(),
        frame: rect(frame)?,
        corner_radius: number(radius)?,
        picture: if matches!(picture, Input::Null) { None } else { Some(integer(picture)?) },
        snapshot_frame: if matches!(snapshot, Input::Null) { None } else { Some(rect(snapshot)?) },
        anchors: anchors
            .iter()
            .map(|&anchor| {
                let &[key, x, y] = list(anchor)? else { return None };
                Some((text(key)?.to_owned(), [number(x)?, number(y)?]))
            })
            .collect::<Option<_>>()?,
        parks,
        timeout: number(timeout)?,
        drop: FlightDrop { scale: number(scale)?, duration: number(duration)?, fade_duration: number(fade)?, spring },
    };
    let concealed = match concealed {
        Input::Null => None,
        Input::List(&[page, Input::Int(element)]) => page_of(page, |page| Some((page.id(), InstanceId(element as u64)))),
        _ => return None,
    };
    let serial = flights.launch(launch, concealed, now)?;
    remember(flights, serial, pages);
    Some(serial)
}

fn remember(flights: &mut Flights, serial: u64, pages: &[Input<'_>]) {
    for &page in pages {
        page_of(page, |page| {
            flights.remember_targets(serial, page);
            Some(())
        });
    }
}

fn page_of<T>(id: Input<'_>, work: impl FnOnce(&Page<'_>) -> Option<T>) -> Option<T> {
    let handle = find::<PageHandle>(integer(id)?)?;
    let guard = handle.try_lock().ok()?;
    work(&guard.as_ref()?.page)
}

fn summary(flights: &Flights, out: &mut Writer) -> Option<()> {
    let fades = flights.posters().iter().any(|poster| poster.faded_at.is_some());
    out.floats(&[flights.next_deadline().unwrap_or(f64::INFINITY)])?;
    out.byte(u8::from(fades) | u8::from(!flights.parked().is_empty()) << 1)?;
    let mut landed: Vec<_> = flights.landings().iter().map(|landing| landing.serial).collect();
    landed.dedup();
    ids(flights.pending().iter().map(|flight| flight.serial), out)?;
    ids(landed.into_iter(), out)?;
    let pictures = flights.pictures();
    out.count(pictures.len())?;
    pictures.into_iter().try_for_each(|picture| out.u32(picture))
}

fn ids(ids: impl ExactSizeIterator<Item = u64>, out: &mut Writer) -> Option<()> {
    out.count(ids.len())?;
    ids.into_iter().try_for_each(|id| out.u64(id))
}

pub(super) fn place(flights: &Flights, page: &mut Page<'_>, hidden: Vec<InstanceId>, slide: [f64; 2], now: f64, out: &mut Writer) -> Option<()> {
    let at = page.id();
    out.byte(flights.sync_page(page, hidden, slide, now).into())?;
    let landings: Vec<_> = flights.landings().iter().filter(|landing| landing.page_id == at).map(|landing| landing.element.0).collect();
    ids(landings.into_iter(), out)?;
    let pending = flights.pending().iter().filter_map(|flight| flight.concealed);
    let landed = flights.landings().iter().filter_map(|landing| landing.concealed);
    let hidden: Vec<_> = pending.chain(landed).filter(|&(page, _)| page == at).map(|(_, element)| element.0).collect();
    ids(hidden.into_iter(), out)
}

pub(super) fn stand_ins(flights: &mut Flights, page: &Page<'_>, serials: Option<&[u64]>, now: f64, out: &mut Writer) -> Option<()> {
    let snapshot = page.snapshot().ok()?;
    let waiting = flights.posters().iter().filter(|poster| poster.page_id == page.id() && poster.faded_at.is_none());
    let asked = waiting.filter(|poster| serials.is_none_or(|serials| serials.contains(&poster.serial))).map(|poster| poster.element);
    let (shown, gone): (HashSet<_>, HashSet<_>) = asked.partition(|&element| snapshot.layout.mounted_instance(element).is_some());
    for element in gone {
        flights.judge_stand_in(page.id(), element, StandIn::Gone, now);
    }
    if shown.is_empty() {
        return Some(());
    }
    let items = snapshot.session.instances();
    let mut written = Some(());
    visit_images(&snapshot, true, |at, name, own, _| {
        let element = items[at].identity;
        if shown.contains(&element) {
            written = written.and_then(|()| {
                out.u64(element.0)?;
                out.string(name)?;
                out.floats(&[own.width, own.height])
            });
        }
    })?;
    written
}

pub(super) fn judge(flights: &mut Flights, page: &Page<'_>, states: &[Input<'_>], now: f64, out: &mut Writer) -> Option<()> {
    for &state in states {
        let &[Input::Int(element), state] = list(state)? else { return None };
        let state = [StandIn::Gone, StandIn::Waits, StandIn::Drawn].into_iter().nth(integer(state)?)?;
        flights.judge_stand_in(page.id(), InstanceId(element as u64), state, now);
    }
    summary(flights, out)
}

pub(super) fn catch(live: &mut LivePage, request: &[Input<'_>], out: &mut Writer) -> Option<()> {
    let &[deck, now, since, placement, visible] = request else { return None };
    let &[a, b, c, d, tx, ty] = list(placement)? else { return None };
    let placement = Affine { a: number(a)?, b: number(b)?, c: number(c)?, d: number(d)?, tx: number(tx)?, ty: number(ty)? };
    let (now, since, visible) = (number(now)?, number(since)?, rect(visible)?);
    live.page.with_session(|session| session.step(&[])).ok()?;
    FlightDeck::find(deck)?.with(|flights| {
        let images = |snapshot: &Snapshot<'_, '_>, spots: &[FlightSpot]| {
            let mounted = |spot: &FlightSpot| snapshot.layout.mounted_instance(spot.identity);
            let targets = spots.iter().filter(|spot| spot.stands_in).filter_map(mounted).collect();
            let bounds = spots.iter().map(|spot| spot.content).reduce(union);
            let found = bounds.and_then(|bounds| stand_in_images(snapshot, &targets, bounds)).unwrap_or_default();
            found.into_iter().map(|(_, _, image)| image).collect()
        };
        let waited = (flights.pending().len(), flights.landings().len());
        let caught = flights.catch(&mut live.page, placement, Some(visible), now, since, images).ok()?;
        let landed: Vec<_> = caught.iter().flat_map(|flight| &flight.spots).map(|spot| spot.identity.0).collect();
        let serials: Vec<_> = caught.iter().map(|flight| flight.serial).collect();
        out.byte((waited != (flights.pending().len(), flights.landings().len())).into())?;
        ids(landed.into_iter(), out)?;
        stand_ins(flights, &live.page, Some(&serials), now, out)
    })
}
