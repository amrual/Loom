use super::{Input, LivePage, flight_deck::FlightDeck, frame::Writer, input::integer, list, number, text};
use crate::mac_display;
use loom_render::page_paint::PagePaint;
use loom_runtime::{
    controls::field_capture::{protected_ancestor, protected_group},
    identity::InstanceId,
    layout::tree::Kind,
    model::Frame,
    page::{
        Snapshot,
        flights::{self as rt, FlightDelivery, FlightDeliveryRequest, StandInImage},
    },
};
use std::collections::HashSet;

pub(crate) fn origin(s: &Snapshot<'_, '_>, at: usize) -> Option<f64> {
    rt::target_origin(s, at)
}

pub(super) fn known(s: &Snapshot<'_, '_>, name: &str, mounted: bool, out: &mut Writer) -> Option<()> {
    for identity in rt::known_targets(s, name) {
        if mounted {
            let Some(at) = s.layout.mounted_instance(InstanceId(identity)) else { continue };
            let at = at as usize;
            if rt::target_spec(s.session, at, Some(name)).is_none() || rt::place(s, at, None).is_none() || protected_group(s, at) {
                continue;
            }
        }
        out.u64(identity)?;
    }
    Some(())
}

pub(super) fn source(s: &Snapshot<'_, '_>, name: &str, mounted: bool, out: &mut Writer) -> Option<()> {
    let found = rt::find_source(s, name)?;
    write_route(s, found.instance as usize, found.frame, mounted, out)?;
    if mounted {
        Some(())
    } else {
        super::queries::write_target(s.session, found.instance, out)
    }
}

fn write_route(s: &Snapshot<'_, '_>, at: usize, frame: Frame, mounted: bool, out: &mut Writer) -> Option<()> {
    if protected_group(s, at) {
        return None;
    }
    out.0.reserve(48);
    let items = s.session.instances();
    if !mounted {
        out.u32(items[at].node.0)?;
        out.u32(mac_display::name(items, at))?;
    }
    out.floats(&[frame.x, frame.y, frame.width, frame.height])?;
    if mounted {
        out.u64(items[at].identity.0)?;
    }
    Some(())
}

pub(super) fn route(s: &Snapshot<'_, '_>, identity: u64, mounted: bool, out: &mut Writer) -> Option<()> {
    let at = s.layout.mounted_instance(InstanceId(identity))? as usize;
    write_route(s, at, rt::place(s, at, None)?.0, mounted, out)
}

pub(super) fn covers(s: &Snapshot<'_, '_>, ids: &[Input<'_>], serials: &[Input<'_>], out: &mut Writer) -> Option<()> {
    if ids.len() != serials.len() || ids.len() > mac_display::MOST_ROUTES {
        return None;
    }
    let mut groups = std::collections::HashMap::<i64, Vec<usize>>::new();
    for (index, &serial) in serials.iter().enumerate() {
        if matches!(serial, Input::Null) { continue; }
        let Input::Int(serial) = serial else { return None };
        groups.entry(serial).or_default().push(index);
    }
    for group in groups.values() {
        let mut targets = HashSet::new();
        let bounds = group.iter().filter_map(|&index| {
            let Input::Int(identity) = ids[index] else { return None };
            let at = s.layout.mounted_instance(InstanceId(identity as u64))? as usize;
            let spec = rt::target_spec(s.session, at, None)?;
            let (frame, _) = rt::place(s, at, None)?;
            if protected_group(s, at) {
                return None;
            }
            if spec.stands_in {
                targets.insert(at as u32);
            }
            Some(rt::content(spec.inset, frame))
        }).reduce(rt::union);
        let Some(bounds) = bounds else { continue };
        for (at, name, cover) in stand_in_images(s, &targets, bounds)? {
            let &index = group.iter().find(|&&index| matches!(ids[index], Input::Int(id) if id as u64 == cover.target.0))?;
            out.count(index)?;
            out.string(&name)?;
            out.count(at)?;
            out.floats(&[cover.crop.x, cover.crop.y, cover.crop.width, cover.crop.height])?;
        }
    }
    Some(())
}

pub(super) fn visit_images(s: &Snapshot<'_, '_>, held: bool, mut visit: impl FnMut(usize, &str, Frame, Frame)) -> Option<()> {
    let paint = PagePaint::new(s.session);
    let wanted = |kind| kind == Kind::Image;
    paint
        .visit_controls(s.layout, s.display.drawing()?, held, wanted, |_, _, layer, transform, _, hidden, _| {
            if held || !hidden {
                visit(layer.instance as usize, &paint.shown_image_name(s.layout, &layer)?, layer.frame, transform.bounds(layer.frame));
            }
            Ok(())
        })
        .ok()
}

pub(super) fn stand_in_images(s: &Snapshot<'_, '_>, targets: &HashSet<u32>, bounds: Frame) -> Option<Vec<(usize, String, StandInImage)>> {
    let mut found = Vec::new();
    if targets.is_empty() {
        return Some(found);
    }
    let items = s.session.instances();
    visit_images(s, false, |at, name, _, shown| {
        let target = std::iter::successors(items[at].parent, |&index| items[index as usize].parent).find(|index| targets.contains(index));
        if let Some(target) = target
            && !protected_ancestor(s.session, at)
            && let Some(crop) = rt::crop(shown, bounds)
        {
            let image = StandInImage { target: items[target as usize].identity, element: items[at].identity, crop };
            found.push((at, name.to_owned(), image));
        }
    })?;
    Some(found)
}

pub(super) fn rect(value: Input<'_>) -> Option<Frame> {
    let &[x, y, w, h] = list(value)? else { return None };
    let r = rt::target_inset(&[number(x)?, number(y)?, number(w)?, number(h)?]);
    rt::visible(r).then_some(r)
}

#[repr(u8)]
enum Delivery {
    Pending,
    Excluded,
    Expired,
    Landed,
}

impl Delivery {
    fn write(self, bounded: bool, out: &mut Writer) -> Option<()> {
        if bounded {
            out.byte(self as u8)
        } else {
            out.count(0)
        }
    }
}

fn points<'a>(anchors: &[Input<'a>]) -> Option<Vec<(&'a str, [f64; 2])>> {
    anchors.iter().map(|&point| {
        let &[key, x, y] = list(point)? else { return None };
        Some((text(key)?, [number(x)?, number(y)?]))
    }).collect()
}

pub(super) fn deliver(live: &mut LivePage, args: &[Input<'_>], out: &mut Writer) -> Option<()> {
    if let &[deck, window, serial, since, source, image, Input::List(anchors), visible] = args {
        let (result, timeout) = FlightDeck::find(deck)?.with(|flights| {
            flights.deliver_in_window(
                integer(serial)?, integer(window)?, &mut live.page, number(since)?, rect(source)?, rect(image)?,
                &points(anchors)?, rect(visible)?, live.surface.reduces_motion,
            ).ok()
        })?;
        return receipt(result, true, Some(timeout), out);
    }
    let &[
        Input::Text(name),
        since,
        source,
        image,
        radius,
        ghost,
        Input::List(anchors),
        visible,
        Input::List(known),
        ref limit @ ..,
    ] = args
    else {
        return None;
    };
    let (source, image, visible) = (rect(source)?, rect(image)?, rect(visible)?);
    let arrival = number(since).filter(|t| t.is_finite())?;
    let corner_radius = number(radius).filter(|v| v.is_finite())?;
    let ghost = match ghost {
        Input::Null => None,
        Input::Text(value) => Some(value),
        _ => return None,
    };
    let deadline = match limit {
        [] => None,
        [end] => Some(number(*end).filter(|t| t.is_finite())?),
        _ => return None,
    };
    let bounded = deadline.is_some();
    let anchors = points(anchors)?;
    let known = known
        .iter()
        .filter_map(|k| match k {
            Input::Int(n) => Some(*n as u64),
            _ => None,
        })
        .collect::<HashSet<_>>();
    let request = FlightDeliveryRequest {
        name,
        since: arrival,
        source,
        snapshot: image,
        corner_radius,
        ghost,
        anchors: &anchors,
        visible,
        known: &known,
        deadline,
        reduces_motion: live.surface.reduces_motion,
        limit: mac_display::MOST_ROUTES,
    };
    receipt(live.page.deliver_flight(&request).ok()?, bounded, None, out)
}

fn receipt(result: FlightDelivery, bounded: bool, timeout: Option<f64>, out: &mut Writer) -> Option<()> {
    match result {
        FlightDelivery::Pending => Delivery::Pending.write(bounded, out),
        FlightDelivery::Excluded => Delivery::Excluded.write(bounded, out),
        FlightDelivery::Expired => Delivery::Expired.write(bounded, out),
        FlightDelivery::Landed { spots, .. } => {
            if bounded {
                out.byte(Delivery::Landed as u8)?;
            }
            out.count(spots.len())?;
            for spot in &spots {
                out.u64(spot.identity.0)?;
                out.floats(&[spot.hold])?;
                if let Some(timeout) = timeout {
                    out.floats(&[spot.hold + timeout])?;
                }
            }
            Some(())
        }
    }
}
