use super::{Page, Snapshot};
use crate::{
    controls::field_capture::{protected_ancestor, protected_group},
    display::FlightCover,
    host::Effect,
    identity::InstanceId,
    layout::{
        style::flag,
        tree::{Kind, NIL, Tree},
    },
    model::{Frame, Value},
    session::{Event, Input, Session},
    values::{Error, Result},
};
use loom_motion::{Curve, CurveKind};
use std::collections::{HashMap, HashSet};

pub const FLIGHT_SOURCE: u16 = 273;
pub const FLIGHT_TARGET: u16 = 274;
pub const ON_FLIGHT: u16 = 275;
const CORNER_RADIUS: u16 = 19;
const IMAGE: u16 = 29;
pub const GHOST_PREFIX: &str = "loom.flight:";
pub const STAND_IN_POLL_INTERVAL: f64 = 0.05;
pub const STAND_IN_FADE_DURATION: f64 = 0.1;
pub const MOST_ROUTES: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FlightDrop {
    pub scale: f64,
    pub duration: f64,
    pub fade_duration: f64,
    pub spring: bool,
}

impl Default for FlightDrop {
    fn default() -> Self {
        Self::fade()
    }
}

impl FlightDrop {
    pub const fn fade() -> Self {
        Self {
            scale: 1.,
            duration: 0.15,
            fade_duration: 0.15,
            spring: false,
        }
    }

    pub fn new(scale: f64, duration: f64, fade_duration: Option<f64>, spring: bool) -> Self {
        let duration = duration.max(0.01);
        let fade_duration = fade_duration.unwrap_or(duration).max(0.01);
        Self {
            scale,
            duration,
            fade_duration,
            spring,
        }
    }

    pub fn shrink(scale: f64, duration: f64, fade_duration: f64) -> Self {
        Self::new(scale, duration, Some(fade_duration), true)
    }

    pub fn span(self) -> f64 {
        self.duration.max(0.01).max(self.fade_duration.max(0.01))
    }

    pub fn look(self, elapsed: f64) -> DropLook {
        drop_look(self.scale, self.duration, self.fade_duration, self.spring, elapsed)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DropLook {
    pub duration: f64,
    pub fade: f64,
    pub span: f64,
    pub opacity: f64,
    pub scale: f64,
    pub zoom: bool,
}

pub fn drop_look(scale: f64, duration: f64, fade: f64, spring: bool, elapsed: f64) -> DropLook {
    let duration = duration.max(0.01);
    let fade = fade.max(0.01);
    let progress = |duration| {
        if spring {
            Curve::new(
                CurveKind::Spring {
                    mass: 3.,
                    stiffness: 1000.,
                    damping: 500.,
                    spring_duration: 0.5,
                },
                duration,
                0.,
            )
        } else {
            Curve::named("easeInOut", duration, 0.)
        }
        .progress(elapsed)
    };
    let mut result = DropLook {
        duration,
        fade,
        span: duration.max(fade),
        zoom: scale != 1.,
        ..Default::default()
    };
    if elapsed.is_finite() {
        result.opacity = (1. - progress(fade)).clamp(0., 1.);
        result.scale = if result.zoom {
            (1. + (scale - 1.) * progress(duration)).max(0.)
        } else {
            1.
        };
    }
    result
}

pub fn visible(frame: Frame) -> bool {
    frame.width > 0. && frame.height > 0.
}

pub fn content(inset: Frame, frame: Frame) -> Frame {
    if visible(inset) {
        Frame {
            x: frame.x + inset.x,
            y: frame.y + inset.y,
            ..inset
        }
    } else {
        frame
    }
}

pub fn crop(frame: Frame, bounds: Frame) -> Option<Frame> {
    if !visible(bounds) || !visible(frame) {
        return None;
    }
    let min_x = frame.x.max(bounds.x);
    let min_y = frame.y.max(bounds.y);
    let max_x = (frame.x + frame.width).min(bounds.x + bounds.width);
    let max_y = (frame.y + frame.height).min(bounds.y + bounds.height);
    let width = max_x - min_x;
    let height = max_y - min_y;
    if width <= 0. || height <= 0. {
        return None;
    }
    Some(Frame {
        x: (min_x - bounds.x) / bounds.width,
        y: (min_y - bounds.y) / bounds.height,
        width: width / bounds.width,
        height: height / bounds.height,
    })
}

pub fn accepts(frame: Frame, bounds: Frame) -> bool {
    visible(frame)
        && frame.x + 1. >= bounds.x
        && frame.y + 1. >= bounds.y
        && frame.x + frame.width - 1. <= bounds.x + bounds.width
        && frame.y + frame.height - 1. <= bounds.y + bounds.height
}

pub fn target_inset(sides: &[f64]) -> Frame {
    if let &[x, y, width, height] = sides
        && sides.iter().all(|v| v.is_finite())
        && width > 0.
        && height > 0.
    {
        Frame {
            x,
            y,
            width,
            height,
        }
    } else {
        Frame::default()
    }
}

pub fn union(a: Frame, b: Frame) -> Frame {
    let (x, y) = (a.x.min(b.x), a.y.min(b.y));
    Frame {
        x,
        y,
        width: (a.x + a.width).max(b.x + b.width) - x,
        height: (a.y + a.height).max(b.y + b.height) - y,
    }
}

pub fn parked_frame(snapshot_frame: Option<Frame>, launch_frame: Frame) -> Frame {
    snapshot_frame.unwrap_or(launch_frame)
}

pub fn should_fade_stand_in(now: f64, until: f64, has_visible_pixels: bool) -> bool {
    now >= until || has_visible_pixels
}

pub fn stand_in_opacity(elapsed: f64) -> f64 {
    if !elapsed.is_finite() {
        return 1.;
    }
    let progress = Curve::named("easeInOut", STAND_IN_FADE_DURATION, 0.).progress(elapsed);
    (1. - progress).clamp(0., 1.)
}

pub fn ghost_name(serial: u64) -> String {
    format!("{GHOST_PREFIX}{serial}")
}

pub fn parse_ghost_serial(name: &str) -> Option<u64> {
    name.strip_prefix(GHOST_PREFIX)?.parse().ok()
}

pub fn frame_on_page(tree: &Tree, element: u32) -> Frame {
    let mut frame = tree.n(element).frame;
    let mut at = tree.n(element).parent;
    while at != NIL {
        let (outer, offset) = (tree.n(at).frame, tree.offset(at));
        frame.x += outer.x - offset.x;
        frame.y += outer.y - offset.y;
        at = tree.n(at).parent;
    }
    frame
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FlightTargetSpec {
    pub hold: f64,
    pub inset: Frame,
    pub stands_in: bool,
}

pub fn target_spec(session: &Session<'_>, at: usize, name: Option<&str>) -> Option<FlightTargetSpec> {
    let props = session.instances().get(at)?.properties.slice(session.properties())?;
    let Value::Record(record) = props.iter().rev().find(|p| p.key == FLIGHT_TARGET)?.value else {
        return None;
    };
    let values = session.values();
    let (keys, fields) = values.record(record).ok()?;
    let field = |key| {
        fields
            .get(keys.iter().position(|&id| values.string(id).ok() == Some(key))?)
            .copied()
    };
    let Value::String(id) = field("id")? else { return None };
    let id = values.string(id).ok()?;
    if id.is_empty() || name.is_some_and(|name| id != name) {
        return None;
    }
    let hold = field("hold")
        .and_then(|v| values.double(v))
        .filter(|v| v.is_finite())
        .unwrap_or(0.5)
        .clamp(0., 5.);
    let mut inset = Frame::default();
    if let Some(Value::List(range)) = field("content")
        && let &[x, y, w, h] = values.list(range).ok()?
    {
        inset = target_inset(&[x, y, w, h].map(|v| values.double(v).unwrap_or(f64::NAN)));
    }
    let stands_in = field("standIn").is_some_and(|v| values.truth(v).unwrap_or(false));
    Some(FlightTargetSpec {
        hold,
        inset,
        stands_in,
    })
}

pub fn target_origin(snapshot: &Snapshot<'_, '_>, at: usize) -> Option<f64> {
    target_spec(snapshot.session, at, None)?;
    Some(frame_on_page(&snapshot.layout.layout.tree, snapshot.layout.element(at)?).y)
}

pub fn flight_handler(session: &Session<'_>, mut at: u32) -> Option<u32> {
    loop {
        let item = session.instances().get(at as usize)?;
        let props = item.properties.slice(session.properties())?;
        if props.iter().any(|p| p.key == ON_FLIGHT && p.action.is_some()) {
            return Some(at);
        }
        at = item.parent?;
    }
}

fn at_bottom(snapshot: &Snapshot<'_, '_>, element: u32) -> bool {
    let tree = &snapshot.layout.layout.tree;
    tree.anchors_bottom(element)
        && tree
            .scroll(element)
            .is_some_and(|scroll| scroll.content.height - tree.n(element).frame.height - scroll.offset.y <= 0.5)
}

pub fn place(snapshot: &Snapshot<'_, '_>, at: usize, known: Option<&HashSet<u64>>) -> Option<(Frame, bool)> {
    let tree = &snapshot.layout.layout.tree;
    let element = snapshot.layout.element(at)?;
    let frame = frame_on_page(tree, element);
    let mut exposed = true;
    let mut ancestor = element;
    while ancestor != NIL {
        if !tree.is_live(ancestor) || tree.style(ancestor).has(flag::HIDDEN) {
            return None;
        }
        if ancestor != element
            && tree.n(ancestor).kind == Kind::Scroll
            && let Some(scroll) = tree.scroll(ancestor)
        {
            let mut viewport = frame_on_page(tree, ancestor);
            viewport.y += scroll.inset_top;
            viewport.height -= scroll.inset_top + scroll.inset_bottom;
            exposed &= accepts(frame, viewport);
            if tree.anchors_bottom(ancestor)
                && let Some(known) = known
                && let Some(owner) = snapshot.layout.instance(ancestor)
                && known.contains(&snapshot.session.instances()[owner as usize].identity.0)
            {
                exposed &= at_bottom(snapshot, ancestor);
            }
        }
        ancestor = tree.n(ancestor).parent;
    }
    Some((frame, exposed))
}

pub fn known_targets(snapshot: &Snapshot<'_, '_>, name: &str) -> Vec<u64> {
    let before = snapshot.session.effects().iter().find_map(|effect| {
        let Effect::Emit {
            name: key,
            args,
            next_identity,
            ..
        } = effect
        else {
            return None;
        };
        let Value::String(id) = *args.first()? else { return None };
        let values = snapshot.session.values();
        (values.string(*key).ok()? == "launchFlight" && values.string(id).ok()? == name)
            .then_some(*next_identity)
    });
    let mut out = Vec::new();
    for (at, item) in snapshot.session.instances().iter().enumerate() {
        if before.is_some_and(|next| item.identity.0 >= next) {
            continue;
        }
        if target_spec(snapshot.session, at, Some(name)).is_some()
            || (item.kind == Kind::Scroll as u8
                && snapshot
                    .layout
                    .element(at)
                    .is_some_and(|element| at_bottom(snapshot, element)))
        {
            out.push(item.identity.0);
        }
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FlightSource {
    pub instance: u32,
    pub identity: InstanceId,
    pub frame: Frame,
    pub corner_radius: f64,
}

pub fn find_source(snapshot: &Snapshot<'_, '_>, name: &str) -> Option<FlightSource> {
    if name.is_empty() {
        return None;
    }
    let values = snapshot.session.values();
    for (at, item) in snapshot.session.instances().iter().enumerate() {
        let props = item.properties.slice(snapshot.session.properties())?;
        let Some(Value::String(id)) = props
            .iter()
            .rev()
            .find(|p| p.key == FLIGHT_SOURCE && p.action.is_none())
            .map(|p| p.value)
        else {
            continue;
        };
        if values.string(id).ok() != Some(name) {
            continue;
        }
        let Some((frame, _)) = place(snapshot, at, None) else {
            continue;
        };
        if !visible(frame) {
            continue;
        }
        if protected_group(snapshot, at) {
            return None;
        }
        let corner_radius = props
            .iter()
            .rev()
            .find(|p| p.key == CORNER_RADIUS && p.action.is_none())
            .and_then(|p| values.double(p.value))
            .filter(|v| v.is_finite() && *v >= 0.)
            .unwrap_or(0.);
        return Some(FlightSource {
            instance: at as u32,
            identity: item.identity,
            frame,
            corner_radius,
        });
    }
    None
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FlightSpot {
    pub instance: u32,
    pub identity: InstanceId,
    pub handler: Option<u32>,
    pub frame: Frame,
    pub content: Frame,
    pub hold: f64,
    pub stands_in: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum SpotSearch {
    Pending,
    Excluded,
    Found { spots: Vec<FlightSpot>, union: Frame },
}

pub fn find_spots(
    snapshot: &Snapshot<'_, '_>,
    name: &str,
    visible_rect: Frame,
    known: &HashSet<u64>,
    limit: usize,
) -> SpotSearch {
    let mut spots = Vec::new();
    for (at, item) in snapshot.session.instances().iter().enumerate() {
        let Some(spec) = target_spec(snapshot.session, at, Some(name)) else {
            continue;
        };
        if known.contains(&item.identity.0) {
            continue;
        }
        let Some((frame, exposed)) = place(snapshot, at, Some(known)) else {
            continue;
        };
        if protected_group(snapshot, at) {
            return SpotSearch::Excluded;
        }
        if !exposed || spots.len() == limit || !accepts(frame, visible_rect) {
            return SpotSearch::Pending;
        }
        let content_frame = content(spec.inset, frame);
        spots.push(FlightSpot {
            instance: at as u32,
            identity: item.identity,
            handler: flight_handler(snapshot.session, at as u32),
            frame,
            content: content_frame,
            hold: spec.hold,
            stands_in: spec.stands_in,
        });
    }
    let Some(bounds) = spots.iter().map(|t| t.content).reduce(union) else {
        return SpotSearch::Pending;
    };
    SpotSearch::Found {
        spots,
        union: bounds,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct StandInImage {
    pub target: InstanceId,
    pub instance: u32,
    pub identity: InstanceId,
    pub name: String,
    pub crop: Frame,
}

pub fn stand_in_images(
    snapshot: &Snapshot<'_, '_>,
    spots: &[FlightSpot],
    bounds: Frame,
) -> Vec<StandInImage> {
    let items = snapshot.session.instances();
    let targets: HashMap<u32, InstanceId> = spots
        .iter()
        .filter(|spot| spot.stands_in && !protected_group(snapshot, spot.instance as usize))
        .map(|spot| (spot.instance, spot.identity))
        .collect();
    if targets.is_empty() || !visible(bounds) {
        return Vec::new();
    }
    let values = snapshot.session.values();
    let mut out = Vec::new();
    for (at, item) in items.iter().enumerate() {
        if item.kind != Kind::Image as u8 {
            continue;
        }
        let Some(element) = snapshot.layout.element(at) else {
            continue;
        };
        let Some((frame, _)) = place(snapshot, at, None) else {
            continue;
        };
        if protected_ancestor(snapshot.session, at) {
            continue;
        }
        let mut parent = item.parent;
        let mut target = None;
        while let Some(index) = parent {
            if let Some(&id) = targets.get(&index) {
                target = Some(id);
                break;
            }
            parent = items[index as usize].parent;
        }
        let Some(target) = target else {
            continue;
        };
        let Some(crop_rect) = crop(frame, bounds) else {
            continue;
        };
        let name_key = snapshot.layout.state_image(element).unwrap_or(IMAGE);
        let name = item
            .properties
            .slice(snapshot.session.properties())
            .and_then(|props| {
                props
                    .iter()
                    .rev()
                    .find(|p| p.key == name_key && p.action.is_none())
                    .and_then(|p| values.text(p.value).ok())
            })
            .unwrap_or_default();
        out.push(StandInImage {
            target,
            instance: at as u32,
            identity: item.identity,
            name,
            crop: crop_rect,
        });
    }
    out
}

pub struct FlightDeliveryRequest<'a> {
    pub name: &'a str,
    pub since: f64,
    pub source: Frame,
    pub snapshot: Frame,
    pub corner_radius: f64,
    pub ghost: Option<&'a str>,
    pub anchors: &'a [(&'a str, [f64; 2])],
    pub visible: Frame,
    pub known: &'a HashSet<u64>,
    pub deadline: Option<f64>,
    pub reduces_motion: bool,
    pub limit: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub enum FlightDelivery {
    Pending,
    Excluded,
    Expired,
    Landed { spots: Vec<FlightSpot>, union: Frame },
}

fn local_rect(rect: Frame, origin: Frame) -> [(&'static str, Input<'static>); 4] {
    [
        ("x", Input::Double(rect.x - origin.x)),
        ("y", Input::Double(rect.y - origin.y)),
        ("w", Input::Double(rect.width)),
        ("h", Input::Double(rect.height)),
    ]
}

impl Page<'_> {
    pub fn id(&self) -> u64 {
        self.session_id
    }

    pub fn surface(&self) -> super::Surface {
        self.surface
    }

    pub fn media_offset(&self) -> f64 {
        self.media.map_or(0.0, |media| media.offset)
    }

    pub fn has_flight_targets(&self) -> bool {
        self.session
            .document()
            .tree
            .properties
            .iter()
            .any(|p| p.key == FLIGHT_TARGET)
    }

    pub fn has_flight_sources(&self) -> bool {
        self.session
            .document()
            .tree
            .properties
            .iter()
            .any(|p| p.key == FLIGHT_SOURCE)
    }

    pub fn flight_source(&self, name: &str) -> Result<Option<FlightSource>> {
        let snapshot = self.snapshot()?;
        Ok(find_source(&snapshot, name))
    }

    pub fn flight_known_targets(&self, name: &str) -> Result<Vec<u64>> {
        let snapshot = self.snapshot()?;
        Ok(known_targets(&snapshot, name))
    }

    pub fn deliver_flight(&mut self, request: &FlightDeliveryRequest<'_>) -> Result<FlightDelivery> {
        if !visible(request.source)
            || !visible(request.snapshot)
            || !visible(request.visible)
            || !request.since.is_finite()
            || !request.corner_radius.is_finite()
            || request.deadline.is_some_and(|end| !end.is_finite())
        {
            return Err(Error::InvalidReference);
        }
        if request.deadline.is_some_and(|end| request.since >= end) {
            return Ok(FlightDelivery::Expired);
        }
        if self.surface.reduces_motion || request.reduces_motion {
            return Ok(FlightDelivery::Excluded);
        }
        let found = {
            let snapshot = self.snapshot()?;
            find_spots(&snapshot, request.name, request.visible, request.known, request.limit)
        };
        let (spots, bounds) = match found {
            SpotSearch::Pending => return Ok(FlightDelivery::Pending),
            SpotSearch::Excluded => return Ok(FlightDelivery::Excluded),
            SpotSearch::Found { spots, union } => (spots, union),
        };
        let ghost = request.ghost.map_or(Input::Null, Input::Text);
        for (index, spot) in spots.iter().enumerate() {
            let Some(instance) = spot.handler else { continue };
            self.align_media(request.since);
            let frame = spot.frame;
            let points: Vec<_> = request
                .anchors
                .iter()
                .map(|&(_, [x, y])| [("x", Input::Double(x - frame.x)), ("y", Input::Double(y - frame.y))])
                .collect();
            let keys: Vec<_> = request
                .anchors
                .iter()
                .zip(&points)
                .map(|(&(key, _), p)| (key, Input::Record(p)))
                .collect();
            let [x, y, w, h] = local_rect(request.source, frame);
            let snapshot_rect = local_rect(request.snapshot, frame);
            let content_rect = local_rect(spot.content, frame);
            let union_rect = local_rect(bounds, frame);
            let landing = Input::Record(&[
                x,
                y,
                w,
                h,
                ("since", Input::Double(request.since)),
                ("r", Input::Double(request.corner_radius)),
                ("tw", Input::Double(frame.width)),
                ("th", Input::Double(frame.height)),
                ("anchors", Input::Record(&keys)),
                ("ghost", ghost),
                ("snapshot", Input::Record(&snapshot_rect)),
                ("content", Input::Record(&content_rect)),
                ("union", Input::Record(&union_rect)),
                ("count", Input::Int(spots.len() as i64)),
                ("index", Input::Int(index as i64)),
                ("id", Input::Text(request.name)),
            ]);
            self.with_session(|session| {
                let event = Event::ActivateWith {
                    instance,
                    property: ON_FLIGHT,
                    arguments: &[landing],
                };
                session.project(|session| session.step(&[event]))
            })?;
        }
        Ok(FlightDelivery::Landed {
            spots,
            union: bounds,
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct FlightLaunch {
    pub id: String,
    pub frame: Frame,
    pub corner_radius: f64,
    pub picture: Option<u32>,
    pub snapshot_frame: Option<Frame>,
    pub anchors: Vec<(String, [f64; 2])>,
    pub parks: bool,
    pub timeout: f64,
    pub drop: FlightDrop,
}

impl FlightLaunch {
    pub fn is_visible(&self) -> bool {
        visible(self.frame)
    }

    pub fn wait(&self) -> f64 {
        if self.timeout.is_finite() {
            self.timeout.max(0.05)
        } else {
            1.
        }
    }

    pub fn parked_frame(&self) -> Frame {
        parked_frame(self.snapshot_frame, self.frame)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct LaunchOptions {
    pub snapshot_frame: Option<Frame>,
    pub anchors: Vec<(String, [f64; 2])>,
    pub picture: Option<u32>,
    pub parks: bool,
    pub timeout: f64,
    pub drop: FlightDrop,
    pub conceals: bool,
    pub source_offset: [f64; 2],
}

impl Default for LaunchOptions {
    fn default() -> Self {
        Self {
            snapshot_frame: None,
            anchors: Vec::new(),
            picture: None,
            parks: false,
            timeout: 1.,
            drop: FlightDrop::fade(),
            conceals: false,
            source_offset: [0., 0.],
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PendingFlight {
    pub serial: u64,
    pub launch: FlightLaunch,
    pub source_page: u64,
    pub concealed: Option<(u64, InstanceId)>,
    pub known: HashMap<u64, HashSet<u64>>,
    pub deadline: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ActiveLanding {
    pub serial: u64,
    pub id: String,
    pub page_id: u64,
    pub element: InstanceId,
    pub picture: Option<u32>,
    pub concealed: Option<(u64, InstanceId)>,
    pub end: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ParkedFlight {
    pub serial: u64,
    pub picture: u32,
    pub frame: Frame,
    pub corner_radius: f64,
    pub drop: FlightDrop,
    pub dropped_at: Option<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ParkedVisual {
    pub serial: u64,
    pub picture: u32,
    pub frame: Frame,
    pub corner_radius: f64,
    pub opacity: f64,
    pub scale: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct StandInPoster {
    pub serial: u64,
    pub page_id: u64,
    pub target: InstanceId,
    pub element: InstanceId,
    pub image_name: String,
    pub picture: u32,
    pub crop: Frame,
    pub until: f64,
    pub faded_at: Option<f64>,
}

impl StandInPoster {
    pub fn end(&self) -> Option<f64> {
        self.faded_at.map(|t| t + STAND_IN_FADE_DURATION)
    }

    pub fn opacity(&self, now: f64) -> f64 {
        self.faded_at
            .map_or(1., |start| stand_in_opacity(now - start))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct CaughtFlight {
    pub serial: u64,
    pub id: String,
    pub spots: Vec<FlightSpot>,
    pub union: Frame,
}

#[derive(Clone, Debug, Default)]
pub struct Flights {
    serial: u64,
    pending: Vec<PendingFlight>,
    landings: Vec<ActiveLanding>,
    parked: Vec<ParkedFlight>,
    posters: Vec<StandInPoster>,
    next_poll: Option<f64>,
}

fn shift_frame(frame: Frame, offset: [f64; 2]) -> Frame {
    Frame {
        x: frame.x + offset[0],
        y: frame.y + offset[1],
        ..frame
    }
}

fn parse_emit_launch(session: &Session<'_>, args: &[Value]) -> Option<(String, LaunchOptions)> {
    let Value::String(id) = *args.first()? else { return None };
    let values = session.values();
    let id = values.string(id).ok()?.to_owned();
    let mut options = LaunchOptions::default();
    if let Some(&Value::Record(record)) = args.get(1)
        && let Ok((keys, fields)) = values.record(record)
    {
        let field = |key| {
            fields
                .get(keys.iter().position(|&k| values.string(k).ok() == Some(key))?)
                .copied()
        };
        if let Some(v) = field("parks") {
            options.parks = values.truth(v).unwrap_or(false);
        }
        if let Some(v) = field("timeout").and_then(|v| values.double(v)).filter(|v| v.is_finite()) {
            options.timeout = v;
        }
        if let Some(v) = field("conceals") {
            options.conceals = values.truth(v).unwrap_or(false);
        }
    }
    Some((id, options))
}

impl Flights {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_idle(&self) -> bool {
        self.pending.is_empty()
            && self.landings.is_empty()
            && self.parked.is_empty()
            && self.posters.is_empty()
    }

    pub fn is_pending(&self, id: &str) -> bool {
        self.pending.iter().any(|entry| entry.launch.id == id)
    }

    pub fn is_landing(&self, id: &str) -> bool {
        self.landings.iter().any(|entry| entry.id == id)
    }

    pub fn is_active(&self, id: &str) -> bool {
        self.is_pending(id) || self.is_landing(id)
    }

    pub fn pending(&self) -> &[PendingFlight] {
        &self.pending
    }

    pub fn landings(&self) -> &[ActiveLanding] {
        &self.landings
    }

    pub fn posters(&self) -> &[StandInPoster] {
        &self.posters
    }

    pub fn ghost_picture(&self, name: &str) -> Option<u32> {
        let serial = parse_ghost_serial(name)?;
        self.pending
            .iter()
            .find(|entry| entry.serial == serial)
            .and_then(|entry| entry.launch.picture)
            .or_else(|| {
                self.landings
                    .iter()
                    .find(|entry| entry.serial == serial)
                    .and_then(|entry| entry.picture)
            })
    }

    pub fn holds_concealed(&self, page_id: u64, id: InstanceId) -> bool {
        let key = Some((page_id, id));
        self.pending.iter().any(|entry| entry.concealed == key)
            || self.landings.iter().any(|entry| entry.concealed == key)
    }

    pub fn holds_back(&self, page_id: u64, id: InstanceId) -> bool {
        self.holds_concealed(page_id, id)
            || self
                .landings
                .iter()
                .any(|entry| entry.page_id == page_id && entry.element == id)
    }

    pub fn next_deadline(&self) -> Option<f64> {
        if self.is_idle() {
            return None;
        }
        self.pending
            .iter()
            .map(|entry| entry.deadline)
            .chain(self.landings.iter().map(|entry| entry.end))
            .chain(
                self.parked
                    .iter()
                    .filter_map(|entry| entry.dropped_at.map(|t| t + entry.drop.span())),
            )
            .chain(self.posters.iter().filter_map(StandInPoster::end))
            .chain(self.next_poll)
            .filter(|t| t.is_finite())
            .reduce(f64::min)
    }

    pub fn launch(
        &mut self,
        launch: FlightLaunch,
        source_page: u64,
        concealed: Option<InstanceId>,
        known: HashMap<u64, HashSet<u64>>,
        now: f64,
    ) -> Option<u64> {
        if launch.id.is_empty() || !launch.is_visible() || !now.is_finite() {
            return None;
        }
        self.cancel(&launch.id, false, now);
        self.serial = self.serial.wrapping_add(1);
        let serial = self.serial;
        let deadline = now + launch.wait();
        if launch.parks
            && let Some(picture) = launch.picture
        {
            self.parked.push(ParkedFlight {
                serial,
                picture,
                frame: launch.parked_frame(),
                corner_radius: launch.corner_radius,
                drop: launch.drop,
                dropped_at: None,
            });
        }
        self.pending.push(PendingFlight {
            serial,
            launch,
            source_page,
            concealed: concealed.map(|id| (source_page, id)),
            known,
            deadline,
        });
        Some(serial)
    }

    pub fn launch_from_page(
        &mut self,
        source: &Page<'_>,
        id: &str,
        options: LaunchOptions,
        now: f64,
        other_pages: &[&Page<'_>],
    ) -> Option<u64> {
        if !now.is_finite() {
            return None;
        }
        let found = source.flight_source(id).ok()??;
        self.cancel(id, false, now);
        if source.surface().reduces_motion {
            return None;
        }
        let offset = options.source_offset;
        let frame = shift_frame(found.frame, offset);
        let snapshot_frame = options.snapshot_frame.map(|r| shift_frame(r, offset));
        let anchors = options
            .anchors
            .into_iter()
            .map(|(k, [x, y])| (k, [x + offset[0], y + offset[1]]))
            .collect();
        let mut known: HashMap<u64, HashSet<u64>> = HashMap::new();
        for page in std::iter::once(source).chain(other_pages.iter().copied()) {
            if !page.has_flight_targets() {
                continue;
            }
            if let Ok(ids) = page.flight_known_targets(id)
                && !ids.is_empty()
            {
                known.entry(page.id()).or_default().extend(ids);
            }
        }
        let launch = FlightLaunch {
            id: id.to_owned(),
            frame,
            corner_radius: found.corner_radius,
            picture: options.picture,
            snapshot_frame,
            anchors,
            parks: options.parks,
            timeout: options.timeout,
            drop: options.drop,
        };
        let concealed = options.conceals.then_some(found.identity);
        self.launch(launch, source.id(), concealed, known, now)
    }

    pub fn launch_from_emits(
        &mut self,
        source: &Page<'_>,
        now: f64,
        other_pages: &[&Page<'_>],
        mut configure: impl FnMut(&str, LaunchOptions) -> LaunchOptions,
    ) -> Vec<u64> {
        let requests: Vec<_> = match source.snapshot() {
            Ok(snapshot) => {
                let values = snapshot.session.values();
                snapshot
                    .session
                    .effects()
                    .iter()
                    .filter_map(|effect| {
                        let Effect::Emit { name, args, .. } = effect else { return None };
                        if values.string(*name).ok() != Some("launchFlight") {
                            return None;
                        }
                        parse_emit_launch(snapshot.session, args)
                    })
                    .collect()
            }
            Err(_) => return Vec::new(),
        };
        let mut launched = Vec::new();
        for (id, base) in requests {
            let options = configure(&id, base);
            if let Some(serial) = self.launch_from_page(source, &id, options, now, other_pages) {
                launched.push(serial);
            }
        }
        launched
    }

    pub fn catch(
        &mut self,
        target: &mut Page<'_>,
        target_offset: [f64; 2],
        visible_rect: Option<Frame>,
        now: f64,
    ) -> Result<Vec<CaughtFlight>> {
        if !now.is_finite() {
            return Err(Error::InvalidReference);
        }
        let page_id = target.id();
        self.prune_hidden_landings(target)?;
        self.drop_expired_pending(now);
        if self.pending.is_empty() || !target.has_flight_targets() || target.surface().reduces_motion {
            return Ok(Vec::new());
        }
        let viewport = target.surface().viewport;
        let visible_rect = visible_rect.unwrap_or(Frame {
            x: 0.,
            y: 0.,
            width: viewport.width,
            height: viewport.height,
        });
        if !visible(visible_rect) {
            return Ok(Vec::new());
        }
        let empty_known = HashSet::new();
        let inv_offset = [-target_offset[0], -target_offset[1]];
        let since = now + target.media_offset();
        let mut caught = Vec::new();
        let mut index = 0;
        while index < self.pending.len() {
            let entry = &self.pending[index];
            let source_local = shift_frame(entry.launch.frame, inv_offset);
            let snapshot_local = shift_frame(
                entry.launch.snapshot_frame.unwrap_or(entry.launch.frame),
                inv_offset,
            );
            let anchors_local: Vec<(&str, [f64; 2])> = entry
                .launch
                .anchors
                .iter()
                .map(|(k, [x, y])| (k.as_str(), [x + inv_offset[0], y + inv_offset[1]]))
                .collect();
            let ghost = entry.launch.picture.map(|_| ghost_name(entry.serial));
            let known = entry.known.get(&page_id).unwrap_or(&empty_known);
            let request = FlightDeliveryRequest {
                name: &entry.launch.id,
                since,
                source: source_local,
                snapshot: snapshot_local,
                corner_radius: entry.launch.corner_radius,
                ghost: ghost.as_deref(),
                anchors: &anchors_local,
                visible: visible_rect,
                known,
                deadline: None,
                reduces_motion: false,
                limit: MOST_ROUTES,
            };
            match target.deliver_flight(&request)? {
                FlightDelivery::Landed { spots, union } => {
                    let entry = self.pending.remove(index);
                    self.parked.retain(|parked| parked.serial != entry.serial);
                    target.land_motions(spots.iter().map(|s| s.identity));
                    for spot in &spots {
                        self.landings.push(ActiveLanding {
                            serial: entry.serial,
                            id: entry.launch.id.clone(),
                            page_id,
                            element: spot.identity,
                            picture: entry.launch.picture,
                            concealed: entry.concealed,
                            end: now + spot.hold,
                        });
                    }
                    if let Some(picture) = entry.launch.picture {
                        let stand_ins = {
                            let snap = target.snapshot()?;
                            stand_in_images(&snap, &spots, union)
                        };
                        for image in stand_ins {
                            let hold = spots
                                .iter()
                                .find(|s| s.identity == image.target)
                                .map_or(0.5, |s| s.hold);
                            let until = now + hold + entry.launch.timeout.max(0.);
                            self.posters.retain(|p| !(p.page_id == page_id && p.element == image.identity));
                            self.posters.push(StandInPoster {
                                serial: entry.serial,
                                page_id,
                                target: image.target,
                                element: image.identity,
                                image_name: image.name,
                                picture,
                                crop: image.crop,
                                until,
                                faded_at: None,
                            });
                        }
                        if self.posters.iter().any(|p| p.faded_at.is_none()) && self.next_poll.is_none() {
                            self.next_poll = Some(now + STAND_IN_POLL_INTERVAL);
                        }
                    }
                    caught.push(CaughtFlight {
                        serial: entry.serial,
                        id: entry.launch.id,
                        spots,
                        union,
                    });
                }
                FlightDelivery::Pending | FlightDelivery::Excluded | FlightDelivery::Expired => {
                    index += 1;
                }
            }
        }
        Ok(caught)
    }

    pub fn check_stand_ins(
        &mut self,
        now: f64,
        mut is_shown: impl FnMut(u64, InstanceId) -> bool,
        mut has_visible_pixels: impl FnMut(u64, InstanceId, &str) -> bool,
    ) {
        if !now.is_finite() {
            return;
        }
        self.next_poll = None;
        self.posters.retain_mut(|poster| {
            if let Some(start) = poster.faded_at {
                return start + STAND_IN_FADE_DURATION > now;
            }
            if !is_shown(poster.page_id, poster.element) {
                return false;
            }
            if should_fade_stand_in(
                now,
                poster.until,
                has_visible_pixels(poster.page_id, poster.element, &poster.image_name),
            ) {
                poster.faded_at = Some(now);
            }
            true
        });
        if self.posters.iter().any(|p| p.faded_at.is_none()) {
            self.next_poll = Some(now + STAND_IN_POLL_INTERVAL);
        }
    }

    pub fn step(&mut self, now: f64) {
        if self.is_idle() || !now.is_finite() {
            return;
        }
        self.drop_expired_pending(now);
        self.landings.retain(|landing| landing.end > now);
        self.parked
            .retain(|parked| parked.dropped_at.is_none_or(|start| start + parked.drop.span() > now));
        self.posters
            .retain(|poster| poster.faded_at.is_none_or(|start| start + STAND_IN_FADE_DURATION > now));
        if self.next_poll.is_some_and(|poll| poll <= now) {
            self.next_poll = None;
            for poster in &mut self.posters {
                if poster.faded_at.is_none() && should_fade_stand_in(now, poster.until, false) {
                    poster.faded_at = Some(now);
                }
            }
            if self.posters.iter().any(|p| p.faded_at.is_none()) {
                self.next_poll = Some(now + STAND_IN_POLL_INTERVAL);
            }
        }
    }

    pub fn cancel(&mut self, id: &str, animated: bool, now: f64) {
        let mut dropped_serials = Vec::new();
        self.pending.retain(|entry| {
            if entry.launch.id == id {
                dropped_serials.push(entry.serial);
                false
            } else {
                true
            }
        });
        for serial in &dropped_serials {
            if animated && now.is_finite() {
                if let Some(parked) = self.parked.iter_mut().find(|p| p.serial == *serial) {
                    parked.dropped_at.get_or_insert(now);
                }
            } else {
                self.parked.retain(|p| p.serial != *serial);
            }
        }
        let mut landed_serials = Vec::new();
        self.landings.retain(|entry| {
            if entry.id == id {
                landed_serials.push(entry.serial);
                false
            } else {
                true
            }
        });
        if !dropped_serials.is_empty() || !landed_serials.is_empty() {
            self.posters.retain(|p| {
                !dropped_serials.contains(&p.serial) && !landed_serials.contains(&p.serial)
            });
            if !self.posters.iter().any(|p| p.faded_at.is_none()) {
                self.next_poll = None;
            }
        }
    }

    pub fn end(&mut self) {
        self.pending.clear();
        self.landings.clear();
        self.parked.clear();
        self.posters.clear();
        self.next_poll = None;
    }

    pub fn end_page(&mut self, page_id: u64) {
        self.landings.retain(|entry| entry.page_id != page_id);
        self.posters.retain(|poster| poster.page_id != page_id);
        for entry in &mut self.pending {
            if entry.concealed.is_some_and(|(p, _)| p == page_id) {
                entry.concealed = None;
            }
            entry.known.remove(&page_id);
        }
        for entry in &mut self.landings {
            if entry.concealed.is_some_and(|(p, _)| p == page_id) {
                entry.concealed = None;
            }
        }
        if !self.posters.iter().any(|p| p.faded_at.is_none()) {
            self.next_poll = None;
        }
    }

    pub fn sync_page(&self, page: &mut Page<'_>, slide: [f64; 2], now: f64) -> bool {
        let page_id = page.id();
        let mut hidden = Vec::new();
        for entry in &self.pending {
            if let Some((p, id)) = entry.concealed
                && p == page_id
                && !hidden.contains(&id)
            {
                hidden.push(id);
            }
        }
        let mut lifting = Vec::new();
        for entry in &self.landings {
            if let Some((p, id)) = entry.concealed
                && p == page_id
                && !hidden.contains(&id)
            {
                hidden.push(id);
            }
            if entry.page_id == page_id && !lifting.contains(&entry.element) {
                lifting.push(entry.element);
            }
        }
        let covers: Vec<FlightCover> = self
            .posters
            .iter()
            .filter(|poster| poster.page_id == page_id)
            .map(|poster| FlightCover {
                element: poster.element,
                picture: poster.picture,
                crop: poster.crop,
                opacity: poster.opacity(now),
            })
            .collect();
        page.place_flights(hidden, lifting, slide, covers)
    }

    pub fn parked_visuals(&self, now: f64) -> Vec<ParkedVisual> {
        self.parked
            .iter()
            .filter(|p| p.dropped_at.is_none_or(|start| start + p.drop.span() > now))
            .map(|p| {
                let (opacity, scale) = match p.dropped_at {
                    Some(start) => {
                        let look = p.drop.look(now - start);
                        (look.opacity, look.scale)
                    }
                    None => (1., 1.),
                };
                ParkedVisual {
                    serial: p.serial,
                    picture: p.picture,
                    frame: p.frame,
                    corner_radius: p.corner_radius,
                    opacity,
                    scale,
                }
            })
            .collect()
    }

    fn drop_expired_pending(&mut self, now: f64) {
        let mut expired = Vec::new();
        self.pending.retain(|entry| {
            if entry.deadline <= now {
                expired.push(entry.serial);
                false
            } else {
                true
            }
        });
        for serial in expired {
            if let Some(parked) = self.parked.iter_mut().find(|p| p.serial == serial) {
                parked.dropped_at.get_or_insert(now);
            }
        }
    }

    fn prune_hidden_landings(&mut self, page: &Page<'_>) -> Result<()> {
        let page_id = page.id();
        if !self.landings.iter().any(|l| l.page_id == page_id) {
            return Ok(());
        }
        let snapshot = page.snapshot()?;
        self.landings.retain(|landing| {
            if landing.page_id != page_id {
                return true;
            }
            snapshot
                .layout
                .mounted_instance(landing.element)
                .and_then(|at| place(&snapshot, at as usize, None))
                .is_some()
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn target_clipping_and_normalized_ghost_crop() {
        let bounds = target_inset(&[10., 20., 100., 50.]);
        assert!(accepts(target_inset(&[9., 19., 102., 52.]), bounds));
        assert!(!accepts(target_inset(&[9., 19., 103., 52.]), bounds));
        let clipped = crop(target_inset(&[0., 45., 60., 50.]), bounds).unwrap();
        assert_eq!(
            (clipped.x, clipped.y, clipped.width, clipped.height),
            (0., 0.5, 0.5, 0.5)
        );
        assert!(!visible(target_inset(&[0., 0., 1., f64::INFINITY])));
        assert_eq!(content(target_inset(&[5., 6., 3., 4.]), bounds).x, 15.);
    }

    #[test]
    fn drop_uses_independent_opacity_and_scale_clocks() {
        let start = drop_look(0.5, 0.4, 0.2, false, 0.);
        assert_eq!((start.span, start.opacity, start.scale), (0.4, 1., 1.));
        let midway = drop_look(0.5, 0.4, 0.2, false, 0.2);
        assert_eq!(midway.opacity, 0.);
        assert!((midway.scale - 0.75).abs() < 0.00001);
        let shrink = FlightDrop::shrink(0.6, 0.3, 0.15);
        assert_eq!(shrink.span(), 0.3);
        let end = shrink.look(0.3);
        assert_eq!(end.opacity, 0.);
        assert!((end.scale - 0.6).abs() < 0.05);
    }

    #[test]
    fn ghost_serial_round_trip() {
        assert_eq!(ghost_name(42), "loom.flight:42");
        assert_eq!(parse_ghost_serial("loom.flight:42"), Some(42));
        assert_eq!(parse_ghost_serial("other:42"), None);
        assert_eq!(parse_ghost_serial("loom.flight:bad"), None);
    }
}
