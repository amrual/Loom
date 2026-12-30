use super::{Input, LivePage, frame::Writer, list, number, text};
use crate::mac_display;
use loom_runtime::{
    controls::field_capture::{protected_ancestor, protected_group},
    identity::InstanceId,
    layout::tree::Kind,
    model::Frame,
    page::{
        Snapshot,
        flights::{self as rt, FlightDelivery, FlightDeliveryRequest},
    },
};
use std::collections::HashSet;

pub(crate) fn origin(s: &Snapshot<'_, '_>, at: usize) -> Option<f64> {
    rt::target_origin(s, at)
}

pub(super) fn known(s: &Snapshot<'_, '_>, name: &str, out: &mut Writer) -> Option<()> {
    for identity in rt::known_targets(s, name) {
        out.u64(identity)?;
    }
    Some(())
}

fn mount(s: &Snapshot<'_, '_>, at: usize, out: &mut Writer) -> Option<()> {
    let items = s.session.instances();
    let mut steps = Vec::new();
    let mut index = at;
    while let Some(parent) = items[index].parent {
        steps.push(index);
        index = parent as usize;
    }
    out.u32(items[index].node.0)?;
    out.count(steps.len())?;
    for index in steps.into_iter().rev() {
        let item = &items[index];
        out.u32(item.node.0)?;
        if let Some(key) = item.row_key {
            out.u32(u32::MAX)?;
            out.value(s.session.values(), key, 0)?;
        } else {
            let parent = item.parent? as usize;
            out.count(
                items[parent + 1..index]
                    .iter()
                    .filter(|sibling| sibling.parent == item.parent && sibling.node == item.node)
                    .count(),
            )?;
        }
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
        mount(s, at, out)?;
    }
    Some(())
}

pub(super) fn route(s: &Snapshot<'_, '_>, identity: u64, mounted: bool, out: &mut Writer) -> Option<()> {
    let at = s.layout.mounted_instance(InstanceId(identity))? as usize;
    write_route(s, at, rt::place(s, at, None)?.0, mounted, out)
}

pub(super) fn covers(s: &Snapshot<'_, '_>, ids: &[Input<'_>], mounted: bool, out: &mut Writer) -> Option<()> {
    if ids.len() > mac_display::MOST_ROUTES {
        return None;
    }
    let items = s.session.instances();
    let mut targets = HashSet::new();
    let bounds = ids
        .iter()
        .filter_map(|id| {
            let Input::Int(identity) = *id else { return None };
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
        })
        .reduce(rt::union)?;
    if targets.is_empty() {
        return Some(());
    }
    let paint = loom_render::page_paint::PagePaint::new(s.session);
    let mut covers = Vec::new();
    paint
        .visit_controls(
            s.layout,
            s.display.drawing()?,
            false,
            |kind| kind == Kind::Image,
            |_, _, layer, transform, _, hidden, _| {
                let at = layer.instance as usize;
                if hidden || protected_ancestor(s.session, at) {
                    return Ok(());
                }
                let mut parent = items[at].parent;
                while let Some(index) = parent {
                    if targets.contains(&index) {
                        if let Some(crop) = rt::crop(transform.bounds(layer.frame), bounds) {
                            covers.push((
                                index,
                                at,
                                paint.shown_image_name(s.layout, &layer)?.into_owned(),
                                crop,
                            ));
                        }
                        break;
                    }
                    parent = items[index as usize].parent;
                }
                Ok(())
            },
        )
        .ok()?;
    for (index, at, name, crop) in covers {
        out.u64(items[index as usize].identity.0)?;
        out.string(&name)?;
        if !mounted {
            out.u32(items[at].node.0)?;
            out.u32(mac_display::name(items, at))?;
        }
        out.floats(&[crop.x, crop.y, crop.width, crop.height])?;
        if mounted {
            mount(s, at, out)?;
        }
    }
    Some(())
}

fn rect(value: Input<'_>) -> Option<Frame> {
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

pub(super) fn deliver(live: &mut LivePage, args: &[Input<'_>], out: &mut Writer) -> Option<()> {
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
    let anchors = anchors
        .iter()
        .map(|&point| {
            let &[key, x, y] = list(point)? else { return None };
            Some((text(key)?, [number(x)?, number(y)?]))
        })
        .collect::<Option<Vec<_>>>()?;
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
    match live.page.deliver_flight(&request).ok()? {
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
            }
            Some(())
        }
    }
}
