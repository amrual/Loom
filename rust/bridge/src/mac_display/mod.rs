mod counters;
pub(crate) mod glass;
pub(crate) mod effects;
mod steps;
mod wave;
#[cfg(test)]
mod card_tests;
#[cfg(test)]
mod glass_tests;
#[cfg(test)]
mod copy_tests;
#[cfg(test)]
mod leaving_tests;
#[cfg(test)]
mod loop_tests;
#[cfg(test)]
mod shader_tests;
#[cfg(test)]
mod grid_tests;
#[cfg(test)]
pub(crate) mod slide_tests;
mod particles;
pub(crate) mod panels;
pub(crate) mod scene_letters;
pub(crate) mod fits;
mod leaving;
mod places;
mod scenes;
mod shades;
mod slide;
mod tree;
mod vectors;
use loom_render::recovery::Scope;
pub(crate) use slide::inside;
#[cfg(test)]
pub(crate) use slide::{SlideMove, SlideTurn, slide, turn};
use places::Change;
use tree::{Place, Tree};
use crate::{LoomBridgeAnswer, find, keep, with_page_snapshot};
use loom_render::page_paint::PagePaint;
use loom_runtime::display::{Affine, AlphaFilter, Effect, Grid, Loop, LoopPart, MaskKind, MaskOperand, Mixing, Op, Outline, RowLabel, Scene, Shell, Step};
use loom_runtime::hashing::{Map, Set};
use loom_runtime::layout::tree::Kind;
use loom_runtime::model::{Frame, Value};
use loom_runtime::page::Snapshot;
use loom_runtime::session::EvaluatedProperty;
use loom_runtime::values::Values;
use loom_vectors::geometry::Transform;
use loom_glass::{group as glass_group, lens_plan};
use std::{collections::HashMap, sync::Mutex};

#[repr(C)]
#[derive(Default, Clone, PartialEq)]
pub(super) struct Style {
    pub(super) kind: u32,
    pub(super) flags: u32,
    pub(super) frame: [f64; 4],
    color: [f64; 4],
    pub(super) radii: [f64; 4],
    pub(super) args: [f64; 6],
    shift: [f64; 2],
    inner: [f64; 2],
}

impl Style {
    fn rect(&mut self, r: Frame) {
        self.frame = [r.x, r.y, r.width, r.height];
    }
    fn thumb_lens(&mut self, canvas: Frame, args: [f64; 6]) {
        let [x, y, width, height, progress, scale] = args;
        self.kind = THUMB_LENS;
        self.rect(canvas);
        self.args = args;
        let room = loom_glass::Rect::new(0., 0., canvas.width, canvas.height);
        let Some(plan) = lens_plan::thumb(room, loom_glass::Rect::new(x, y, width, height), progress, scale) else {
            return;
        };
        let array = |r: loom_glass::Rect| [r.x, r.y, r.width, r.height];
        self.flags = THUMB_SHOWN | if plan.surface { THUMB_SURFACE } else { 0 } | if plan.closes { THUMB_CLOSES } else { 0 };
        self.args[4..].copy_from_slice(&[plan.progress, plan.scale]);
        self.color = array(plan.bounds);
        self.radii = array(plan.mask);
        self.inner[0] = plan.corner_radius;
    }
    fn resize(&mut self, motion: Option<(f64, [f64; 4])>) {
        if let Some((duration, points)) = motion {
            self.flags |= RESIZE_FROM_BOTTOM;
            self.color = points;
            if self.kind == 40 { self.radii[1] = duration; } else { self.args[5] = duration; }
        }
    }
    fn control(&mut self, frame: Frame, kind: u8) {
        self.kind = 13;
        self.rect(frame);
        self.flags = u32::from(kind);
    }

    fn moving_mask(&mut self, bounds: Frame, operand: &MaskOperand) -> Option<()> {
        self.kind = 33;
        self.rect(bounds);
        match operand {
            MaskOperand::Sweep { thinking, band, alpha, period } => {
                let default = if *thinking { bounds.width.max(80.) } else { 80. };
                let band = band.unwrap_or(default).max(1.);
                let travel = bounds.width + band;
                let width = bounds.width + 2. * travel;
                let dip = if width > 0. { band / 2. / width } else { 0. };
                self.color = [1., alpha.clamp(0., 1.), 1., 1.];
                self.radii = [0.5 - dip, 0.5, 0.5 + dip, period.clamp(0.05, 60.)];
                self.args = [bounds.x - band / 2., bounds.y + bounds.height / 2.,
                             width, bounds.height, travel, 0.];
                self.flags = u32::from(*thinking);
            }
            MaskOperand::Shimmer => {
                self.color = [0.35, 1., 0.35, 1.];
                self.radii = [0., 0.15, 0.3, 1.6];
                self.args = [-0.6, -0.3, 0., 1., 1.3, 1.6];
                self.flags = 2;
            }
            _ => return None,
        }
        Some(())
    }

    fn shell(&mut self, s: Shell) {
        self.rect(s.frame);
        self.radii = s.radii;
        self.flags = u32::from(s.smooth);
    }
}

#[derive(Clone, Default)]
enum PathRows {
    #[default]
    Empty,
    Shared(std::sync::Arc<[[f64; 7]]>),
    Owned(Vec<[f64; 7]>),
}

impl PathRows {
    fn as_slice(&self) -> &[[f64; 7]] {
        match self {
            Self::Empty => &[],
            Self::Shared(rows) => rows,
            Self::Owned(rows) => rows,
        }
    }

    fn as_ptr(&self) -> *const [f64; 7] {
        self.as_slice().as_ptr()
    }

    fn len(&self) -> usize {
        self.as_slice().len()
    }

    fn push(&mut self, row: [f64; 7]) {
        match self {
            Self::Owned(rows) => rows.push(row),
            Self::Shared(rows) => {
                let mut owned = Vec::with_capacity(rows.len() + 1);
                owned.extend_from_slice(rows);
                owned.push(row);
                *self = Self::Owned(owned);
            }
            Self::Empty => *self = Self::Owned(vec![row]),
        }
    }

    fn extend<I: IntoIterator<Item = [f64; 7]>>(&mut self, iter: I) {
        match self {
            Self::Owned(rows) => rows.extend(iter),
            Self::Shared(rows) => {
                let mut owned = rows.to_vec();
                owned.extend(iter);
                *self = Self::Owned(owned);
            }
            Self::Empty => *self = Self::Owned(iter.into_iter().collect()),
        }
    }
}

impl PartialEq for PathRows {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Empty, Self::Empty) => true,
            (Self::Shared(a), Self::Shared(b)) if std::sync::Arc::ptr_eq(a, b) => true,
            _ => self.as_slice() == other.as_slice(),
        }
    }
}

#[derive(Clone, Default, PartialEq)]
struct Node {
    style: Style,
    name: String,
    resource: u64,
    identity: u64,
    instance: u32,
    resource_instance: u32,
    look: u64,
    children: Vec<u64>,
    rgba: Option<std::sync::Arc<[u8]>>,
    list: Option<scenes::List>,
    shade: Option<shades::Shade>,
    stops: Vec<[f64; 5]>,
    operands: Vec<f64>,
    path: PathRows,
    looped: Option<Box<(Loop, LoopPart)>>,
    pixels: Option<std::sync::Arc<loom_runtime::display::Pixels>>,
    is_leaving: bool,
    edits: u8,
}

impl Tree {
    #[inline(never)]
    fn add_parts(
        &mut self,
        parts: impl IntoIterator<Item = Option<Node>>,
        reserve: &mut impl FnMut(u64, u32) -> Option<(Place, u64)>,
    ) -> Option<Vec<u64>> {
        let mut children = self.take_children();
        for part in parts {
            let part = part?;
            let (place, id) = reserve(part.identity, part.style.kind)?;
            self.add(id, part, place);
            children.push(id);
        }
        Some(children)
    }
}

impl Node {
    fn fitted(&self) -> Style {
        let (mut verbs, mut points) = (Vec::new(), Vec::new());
        for row in self.path.as_slice().iter().take_while(|row| row[0] < 5.) {
            if row[0] == 0. && verbs.last() == Some(&0) {
                verbs.pop();
                points.pop();
            }
            verbs.push(row[0] as u8);
            points.extend(row[1..].chunks_exact(2).take([1, 1, 2, 3, 0][row[0] as usize]).map(|at| [at[0], at[1]]));
        }
        let [_, _, width, height] = self.style.frame;
        let bounds = loom_vectors::extent::path_bounds(&verbs, points.into_iter(), true).ok().flatten();
        let fit = bounds.map_or(Transform::IDENTITY, |bounds| Transform::fit(bounds, width, height));
        let mut style = self.style.clone();
        style.args[5] = fit.a;
        style.inner = [fit.tx, fit.ty];
        style
    }

    #[cfg(test)]
    fn loop_rows(&self, track: &Loop, part: LoopPart) -> Vec<[f64; 7]> {
        let mut rows = Vec::new();
        self.append_loop_rows(track, part, &mut rows);
        rows
    }

    fn append_loop_rows(&self, track: &Loop, part: LoopPart, rows: &mut Vec<[f64; 7]>) {
        if part != LoopPart::Mask || track.is_finite() {
            track.append_rows(part, rows);
            return;
        }
        let s = &self.style;
        let [x, y, width, height] = s.frame;
        let Some(([start, duration, reverses, repeats], segments, windows)) = track.mask_frames([width, height]) else { return };
        let Some(last) = windows.last() else { return };
        let paths: &[u8] = if last.is_inverted { &[14] } else if windows.iter().any(|w| w.radius != last.radius) { &[20, 21, 18] } else { &[20, 21] };
        for &path in paths {
            rows.push([7., path.into(), windows.len() as f64, start, duration, reverses, repeats]);
            for (i, window) in windows.iter().enumerate() {
                let [a, b, c, d] = segments.curve(i).unwrap_or([0., 0., 1., 1.]);
                let time = segments.keys()[i];
                if path == 14 {
                    let shape = cutout([width, height], window.frame, window.radius);
                    rows.push([8., time, shape.len() as f64, a, b, c, d]);
                    rows.extend(shape);
                } else if path == 18 {
                    rows.push([8., time, window.radius, a, b, c, d]);
                } else {
                    let [dx, dy] = if path == 20 { s.inner } else { s.shift };
                    let frame = window.frame;
                    let left = x + dx + frame.x - last.frame.x;
                    let top = y + dy + frame.y - last.frame.y;
                    rows.push([8., time, 1., a, b, c, d]);
                    rows.push([0., left, top, frame.width, frame.height, 0., 0.]);
                }
            }
        }
    }

    fn is_plain(&self) -> bool {
        matches!(self.style.kind, 1..=8 | 14..=17 | 19..=28 | 30..=35 | FIN_CYCLE | ROTATING_ARC | VECTOR_BITMAP | CAPTURE | SCENE)
    }

    fn keeps_its_look(&self) -> bool {
        self.look != 0 || self.is_plain()
    }
}

#[derive(Default)]
struct Presenter {
    glass: glass::Pool,
    pending_images: bool,
    failures: loom_render::recovery::Failures,
    direct_controls: bool,
    raises_in_scrolls: bool,
    stamp: Option<(u64, u64, u64, u64, (bool, bool))>,
    media_fades: Vec<(u32, f64)>,
    keys: LayerKeys,
    next: u64,
    previous: Tree,
    slide: Option<slide::Plan>,
    drawn: Option<slide::Drawn>,
    pictures: loom_render::scene_pictures::ScenePictures,
    scenes: scenes::Scenes,
    files: loom_render::scene_files::Files<crate::scene_files::Ticket>,
    panels: panels::Panels,
    in_panel: bool,
    scene: Box<Scene>,
    vectors: vectors::Cache,
    charts: steps::ChartCache,
    counters: counters::Cache,
    reason: String,
    spare: Tree,
    counts: tree::Ordinals,
    routes: Vec<u64>,
    flight_origins: Vec<(u64, f64)>,
    #[cfg(test)]
    held: Vec<u64>,
    first_child: Map<(usize, u32), (usize, u64)>,
    by_place: Map<tree::Key, usize>,
    by_id: Map<u64, usize>,
    inside: Map<u64, bool>,
    looks: crate::page::host::Looks,
    groups: Vec<(usize, usize, usize)>,
    gone: Vec<bool>,
    changes: Vec<usize>,
    moves: Vec<usize>,
    orders: Vec<usize>,
    slides: Vec<usize>,
    marks: Vec<u32>,
}

fn recycle_vec<T>(vec: &mut Vec<T>, limit: usize) {
    if vec.capacity() > limit {
        *vec = Vec::new();
    } else {
        vec.clear();
    }
}

fn recycle<K, V, S: Default>(map: &mut HashMap<K, V, S>) {
    if map.capacity() > 2048 {
        *map = HashMap::default();
    } else {
        map.clear();
    }
}

#[cfg(test)]
thread_local! { pub(crate) static COLLECTED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) }; }

type SceneBuffers = (Vec<(u64, Node)>, Vec<Place>, Vec<loom_runtime::display::Command>);

thread_local! {
    static SCENE_BUFFERS: std::cell::Cell<Option<SceneBuffers>> = const { std::cell::Cell::new(None) };
}

impl Drop for Presenter {
    fn drop(&mut self) {
        let tree = &mut self.previous;
        let bytes = tree.nodes.capacity() * size_of::<(u64, Node)>()
            + tree.places.capacity() * size_of::<Place>()
            + self.scene.commands.capacity() * size_of::<loom_runtime::display::Command>();
        if bytes == 0 || bytes > 256 * 1024 {
            return;
        }
        tree.nodes.clear();
        tree.places.clear();
        self.scene.commands.clear();
        let _ = SCENE_BUFFERS.try_with(|slot| slot.set(Some((
            std::mem::take(&mut tree.nodes),
            std::mem::take(&mut tree.places),
            std::mem::take(&mut self.scene.commands),
        ))));
    }
}

#[cfg(test)]
pub(crate) fn open() -> LoomBridgeAnswer {
    open_with_controls(false)
}

pub(crate) fn open_with_controls(direct_controls: bool) -> LoomBridgeAnswer {
    let mut presenter = Presenter::default();
    presenter.direct_controls = direct_controls;
    if let Ok(Some(buffers)) = SCENE_BUFFERS.try_with(std::cell::Cell::take) {
        (presenter.spare.nodes, presenter.spare.places, presenter.scene.commands) = buffers;
    }
    keep(|_| 0, || Some(Mutex::new(presenter)))
}

pub(crate) type Sink =
    extern "C" fn(usize, u32, u64, u64, u32, &Style, *const u8, usize, *const u64, usize) -> bool;

fn send_style(sink: Sink, context: usize, event: u32, id: u64, style: &Style) -> bool {
    sink(context, event, id, 0, 0, style, [].as_ptr(), 0, [].as_ptr(), 0)
}

thread_local! {
    static SEND_LOOP_ROWS: std::cell::Cell<Vec<[f64; 7]>> = const { std::cell::Cell::new(Vec::new()) };
}

fn send(sink: Sink, context: usize, event: u32, id: u64, node: &Node) -> bool {
    if let Some(shade) = node.shade.as_ref().filter(|_| event == 0) {
        return shade.send(sink, context, id, node);
    }
    if let Some(list) = node.list.as_ref().filter(|_| event == 2) {
        return scenes::draw(sink, context, id, node, &list.0);
    }
    let looped = node.looped.as_ref().filter(|_| event == 2).map(|looped| {
        let mut rows = SEND_LOOP_ROWS.take();
        rows.extend_from_slice(node.path.as_slice());
        node.append_loop_rows(&looped.0, looped.1, &mut rows);
        if looped.1 == LoopPart::Line && let Some((head, frames, segments)) = looped.0.path_frames() {
            rows.push(head);
            for (i, frame) in frames.iter().enumerate() {
                let [a, b, c, d] = segments.curve(i).unwrap_or([0., 0., 1., 1.]);
                rows.push([8., segments.keys()[i], frame.verbs.len() as f64, a, b, c, d]);
                let mut points = frame.points.clone();
                if node.style.flags & 1 != 0
                    && let Ok(Some(bounds)) = loom_vectors::extent::path_bounds(&frame.verbs, points.iter().copied(), true)
                {
                    let [_, _, width, height] = node.style.frame;
                    let fit = Transform::fit(bounds, width, height);
                    for [x, y] in &mut points {
                        *x = *x * fit.a + fit.tx;
                        *y = *y * fit.d + fit.ty;
                    }
                }
                if let Some(path) = build_mac_rows(&frame.verbs, &points, true) {
                    rows.extend(path);
                }
            }
        }
        rows
    });
    let gradient;
    let (bytes, length) = if event == 2 && !node.stops.is_empty() && node.path.len() > 0 {
        gradient = [node.stops.as_flattened(), node.path.as_slice().as_flattened()].concat();
        (gradient.as_ptr().cast(), gradient.len() * size_of::<f64>())
    } else if let Some(rows) = &looped {
        (rows.as_ptr().cast(), rows.len() * size_of::<[f64; 7]>())
    } else if let Some(rgb) = node.rgba.as_deref().filter(|_| event == 2) {
        (rgb.as_ptr(), rgb.len())
    } else if let Some(image) = node.pixels.as_ref().filter(|_| event == 2) {
        (image.bgra.as_ptr(), image.bgra.len())
    } else if (event == 2 || event == 0 && node.style.kind == FIN_CYCLE) && !node.operands.is_empty() {
        (node.operands.as_ptr().cast(), node.operands.len() * size_of::<f64>())
    } else if event == 2 && !node.stops.is_empty() {
        (node.stops.as_ptr().cast(), node.stops.len() * size_of::<[f64; 5]>())
    } else if event == 2 && matches!(node.style.kind, 20 | 21) || event == 0 && node.style.kind == VECTOR_BITMAP {
        (
            node.path.as_ptr().cast(),
            node.path.len() * size_of::<[f64; 7]>(),
        )
    } else {
        (node.name.as_ptr(), node.name.len())
    };
    let fitted = (event == 2 && node.style.kind == 20 && node.style.flags & 1 != 0).then(|| node.fitted());
    let ok = sink(
        context,
        event,
        id,
        node.identity,
        if event == 0 && node.resource_instance != 0 { node.resource_instance } else { node.instance },
        fitted.as_ref().unwrap_or(&node.style),
        bytes,
        length,
        node.children.as_ptr(),
        node.children.len(),
    );
    if let Some(mut rows) = looped {
        rows.clear();
        if rows.capacity() > 4096 {
            rows.shrink_to(4096);
        }
        SEND_LOOP_ROWS.set(rows);
    }
    ok
}

fn snapped(frame: Frame, scale: f64) -> Frame {
    let mut placed = Grid { backing: scale, factor: 1. }.snapped(frame);
    let leading = |v: f64| (v * scale + 0.5).floor() / scale;
    if frame.x < 0. && frame.width > 0. && (frame.width * scale).fract() == 0. {
        placed.x = leading(frame.x);
        placed.width = frame.width;
    }
    if frame.y < 0. && frame.height > 0. && (frame.height * scale).fract() == 0. {
        placed.y = leading(frame.y);
        placed.height = frame.height;
    }
    placed
}

fn set_hint_beside_caret(label: &mut loom_runtime::controls::field_label::FieldLabel) {
    if label.hint && label.lines.is_some_and(|lines| lines.single_line()) {
        label.frame.y += 1.;
        if label.align == loom_runtime::layout::style::Align::Start {
            (label.frame.x, label.frame.width) = (label.frame.x + 1., (label.frame.width - 1.).max(0.));
        }
    }
}

const BITMAP_SIDE: f64 = 8192.;
const BITMAP_PIXELS: f64 = 4096. * 4096.;

fn tall_text(size: [f64; 2], scale: f64, hosted: bool) -> bool {
    let [horizontal, vertical] = loom_render::page_text::OUTSET;
    let height = (size[1] * scale).ceil() + (vertical * 2. * scale).floor();
    if height <= BITMAP_SIDE || !hosted && height > 8. * (BITMAP_SIDE / 2.) {
        return false;
    }
    let width = (size[0] * scale).ceil() + (horizontal * 2. * scale).floor();
    (1. ..=BITMAP_SIDE).contains(&width) && width * height <= BITMAP_PIXELS
}

fn snapped_text(frame: Frame, scale: f64) -> Frame {
    let placed = snapped(frame, scale);
    let points = |v: f64| (v + 1e-6).floor();
    if points(placed.width) >= points(frame.width) {
        return placed;
    }
    Frame { width: (frame.width * scale - 1e-6).ceil() / scale, ..placed }
}

fn wallpaper_axis(
    size: [f64; 2],
    direction: [f64; 2],
    stops: &mut [[f64; 5]],
) -> Option<([f64; 2], [f64; 2])> {
    let [first, last] = stops else { return None };
    let [x, y] = [size[0] * direction[0], size[1] * direction[1]];
    let span = x.abs() + y.abs();
    let norm = x * x + y * y;
    if !(norm > 0. && last[0] > first[0]) {
        return None;
    }
    let point = |at: f64| {
        let offset = (at - 0.5) * span;
        [0.5 + x * offset / norm, 0.5 + y * offset / norm]
    };
    let axis = (point(first[0]), point(last[0]));
    first[0] = 0.;
    last[0] = 1.;
    Some(axis)
}

const PICTURE: u32 = 10;
const SHOW_PREVIOUS: u32 = 1 << 11;
const KEEP_REQUEST: u32 = 1 << 12;

/// A button of a swiped row: its title as a line the host draws itself, its icon as a picture found by name.
fn row_label(node: &mut Node, label: &RowLabel, frame: Frame, scale: f64, resources: u64) {
    const INSET: f64 = 1.;
    let opacity = label.opacity.clamp(0., 1.);
    node.name = label.text.as_ref().into();
    let style = &mut node.style;
    if let Some(size) = label.size {
        style.kind = 9;
        style.color = label.color;
        style.color[3] *= opacity;
        style.args = [size.into(), font_weight("medium", 0.), 0., INSET, INSET, scale];
        style.rect(Frame { x: frame.x - INSET, y: frame.y - INSET, width: frame.width + 2. * INSET, height: frame.height + 2. * INSET });
    } else if label.text.starts_with("swipe:") {
        // A layer that the host keeps under this name; no element of the page stands behind it.
        style.kind = PICTURE;
        style.flags = 64;
        style.args[0] = opacity;
        style.rect(frame);
        node.instance = u32::MAX;
        node.resource = resources;
    } else {
        style.kind = particles::IMAGE;
        style.flags = 2;
        style.color[3] = opacity;
        style.rect(frame);
        node.resource = resources;
    }
}

#[test]
fn a_row_icon_is_a_picture_found_by_name() {
    let label = RowLabel { text: "star".into(), size: None, color: [1.; 4], opacity: 0.5, flipped: false };
    let mut node = Node::default();
    row_label(&mut node, &label, Frame { x: 1., y: 2., width: 20., height: 20. }, 2., 7);
    assert_eq!((node.style.kind, node.style.color[3], node.resource, node.name.as_str()), (particles::IMAGE, 0.5, 7, "star"));
}

/// The paths of the tracks that the painted layers play.
#[cfg(test)]
pub(crate) fn painted_tracks(page: u64) -> Vec<u32> {
    let mut presenter = Presenter::default();
    let tree = with_page_snapshot(page, |s| presenter.collect(s, 2., &mut None)).flatten().expect("a painted page");
    let mut paths = Vec::new();
    for (_, node) in &tree.nodes {
        if let Some((track, part)) = node.looped.as_deref() {
            let mut rows = Vec::new();
            node.append_loop_rows(track, *part, &mut rows);
            paths.extend(rows.iter().filter(|row| row[0] == 7.).map(|row| row[1] as u32));
        }
    }
    paths
}

#[cfg(test)]
pub(crate) fn painted_scroll_bar(page: u64) -> Option<([f64; 4], Vec<Vec<f64>>)> {
    let mut presenter = Presenter::default();
    let tree = with_page_snapshot(page, |s| presenter.collect(s, 2., &mut None)).flatten().expect("a painted page");
    let (at, _) = tree.places.iter().enumerate().find(|(_, (key, _))| key.1 & !PROTECTED == SCROLL_THUMB)?;
    let node = &tree.nodes[at].1;
    Some((node.style.frame, node.operands.chunks(7).map(<[f64]>::to_vec).collect()))
}

/// The sideways shifts of the groups that the page paints moved.
#[cfg(test)]
pub(crate) fn painted_shifts(page: u64) -> Vec<f64> {
    let mut presenter = Presenter::default();
    let tree = with_page_snapshot(page, |s| presenter.collect(s, 2., &mut None)).flatten().expect("a painted page");
    tree.nodes.iter().filter(|(_, node)| node.style.kind == 6 && node.style.args[4] != 0.).map(|(_, node)| node.style.args[4]).collect()
}

#[cfg(test)]
pub(crate) fn painted_field_names(page: u64) -> Vec<String> {
    let mut presenter = Presenter::default();
    presenter.direct_controls = true;
    let tree = crate::page::with_display(page, |s, labels| {
        labels.direct = true;
        presenter.collect_frame(s, 2., &mut None, Some(labels))
    }).flatten().expect("a painted page");
    tree.nodes.iter().filter(|(_, node)| !node.name.is_empty()).map(|(_, node)| node.name.clone()).collect()
}

#[cfg(test)]
pub(crate) fn painted_names(page: u64) -> Vec<(u32, String)> {
    let mut presenter = Presenter::default();
    let tree = with_page_snapshot(page, |s| presenter.collect(s, 2., &mut None)).flatten().expect("a painted page");
    tree.nodes.iter().filter(|(_, node)| !node.name.is_empty()).map(|(_, node)| (node.style.kind, node.name.clone())).collect()
}

fn show_window(label: &mut loom_runtime::controls::field_label::FieldLabel, window: &loom_runtime::controls::field_window::FieldWindow) {
    let Some(shown) = label.text.get(window.text.clone()) else { return };
    let added = window.mark.map_or(0, char::len_utf8);
    let text: String = window.mark.into_iter().chain(shown.chars()).collect();
    label.suffix = label.suffix.filter(|(at, _)| *at < window.text.end).map(|(at, ink)| (at.saturating_sub(window.text.start) + added, ink));
    label.text = text.into();
}

fn font_weight(name: &str, fallback: f64) -> f64 {
    loom_render::page_font::weight(name).map_or(fallback, |weight| mac_weight(weight.into()))
}

fn mac_weight(weight: f64) -> f64 {
    match weight as i32 {
        100 => -0.8,
        200 => -0.6,
        300 => -0.4,
        400 => 0.,
        500 => 0.23,
        600 => 0.3,
        700 => 0.4,
        800 => 0.56,
        900 => 0.62,
        _ => 0.,
    }
}

fn apply_uniform_span(
    style: &mut Style,
    spans: Value,
    values: loom_runtime::values::Values<'_>,
    theme: &loom_runtime::display::Theme,
) {
    let Value::List(range) = spans else { return };
    let Ok([Value::Record(record)]) = values.list(range) else {
        return;
    };
    let Ok((keys, fields)) = values.record(*record) else {
        return;
    };
    for (&key, &field) in keys.iter().zip(fields) {
        match (values.string(key), field) {
            (Ok("color"), Value::String(id)) => {
                if let Some(color) = values
                    .string(id)
                    .ok()
                    .and_then(|name| theme.resolve_color(name))
                {
                    style.color = color;
                }
            }
            (Ok("size"), value) => {
                if let Some(size) = values.double(value).filter(|n| n.is_finite()) {
                    style.args[0] = size.clamp(1., 200.);
                }
            }
            (Ok("weight"), Value::String(id)) => {
                style.args[1] = font_weight(values.string(id).unwrap_or(""), style.args[1]);
            }
            _ => {}
        }
    }
}

const MAC_PATH_CACHE_SETS: usize = 64;
const MAC_PATH_CACHE_MAX_BYTES: usize = 4096;

struct CachedMacPath {
    hash: u64,
    text: Box<str>,
    rows: Option<PathRows>,
}

#[derive(Default)]
struct MacPathCache {
    sets: Vec<[Option<CachedMacPath>; 2]>,
    next: u64,
}

std::thread_local! {
    static MAC_PATHS: std::cell::RefCell<MacPathCache> = std::cell::RefCell::new(MacPathCache::default());
}

fn build_mac_rows(verbs: &[u8], points: &[[f64; 2]], whole: bool) -> Option<Vec<[f64; 7]>> {
    use loom_vectors::path::{CLOSE, CUBIC, LINE, MOVE, QUAD};
    if !whole {
        return Some(Vec::new());
    }
    let mut rows = Vec::with_capacity(verbs.len());
    let mut points = points.iter();
    for &verb in verbs {
        let count = match verb {
            MOVE | LINE => 1,
            QUAD => 2,
            CUBIC => 3,
            CLOSE => 0,
            _ => return None,
        };
        let mut row = [0.; 7];
        row[0] = f64::from(verb);
        for point in row[1..1 + count * 2].chunks_exact_mut(2) {
            let xy = points.next()?;
            if !xy.iter().all(|x| x.is_finite()) {
                return None;
            }
            point.copy_from_slice(xy);
        }
        rows.push(row);
    }
    Some(rows)
}

fn selection_ink(theme: &loom_runtime::display::Theme, color: u32) -> [f64; 4] {
    if color != 0 {
        return color.to_be_bytes().map(|part| f64::from(part) / 255.);
    }
    theme.resolve_color("selection").unwrap_or_else(|| {
        let [r, g, b, _] = theme.token("accent");
        [r, g, b, 0.3]
    })
}

fn selection_rows(lines: &[Frame]) -> Vec<[f64; 7]> {
    use loom_render::selection_shape::{Step, path, radius};
    let height = lines.iter().map(|line| line.height).reduce(f64::min).unwrap_or(0.);
    let mut rows = Vec::new();
    let radius = radius(height);
    path(lines, radius, radius, 0., |step| rows.push(match step {
        Step::Move([x, y]) => [0., x, y, 0., 0., 0., 0.],
        Step::Line([x, y]) => [1., x, y, 0., 0., 0., 0.],
        Step::Curve(a, b, to) => [3., a[0], a[1], b[0], b[1], to[0], to[1]],
        Step::Close => [4., 0., 0., 0., 0., 0., 0.],
    }));
    rows
}

fn cutout([w, h]: [f64; 2], Frame { x, y, width, height }: Frame, r: f64) -> [[f64; 7]; 15] {
    let far = w + h + width + height + x.abs() + y.abs();
    let (right, bottom) = (x + width, y + height);
    let k = r * (1. - 4. / 3. * (std::f64::consts::SQRT_2 - 1.));
    let start = |x, y| [0., x, y, 0., 0., 0., 0.];
    let line = |x, y| [1., x, y, 0., 0., 0., 0.];
    let close = [4., 0., 0., 0., 0., 0., 0.];
    [
        start(-far, -far), line(2. * far, -far), line(2. * far, 2. * far), line(-far, 2. * far), close,
        start(x + r, y), line(right - r, y),
        [3., right - k, y, right, y + k, right, y + r],
        line(right, bottom - r),
        [3., right, bottom - k, right - k, bottom, right - r, bottom],
        line(x + r, bottom),
        [3., x + k, bottom, x, bottom - k, x, bottom - r],
        line(x, y + r),
        [3., x, y + k, x + k, y, x + r, y], close,
    ]
}

fn mac_path_rows(data: Outline<'_>) -> Option<PathRows> {
    if let Outline::Text(text) = data
        && text.len() <= MAC_PATH_CACHE_MAX_BYTES
    {
        use std::hash::Hasher;
        let mut hasher = loom_runtime::hashing::WordHasher::default();
        hasher.write(text.as_bytes());
        let hash = hasher.finish();
        let set = (hash as usize) & (MAC_PATH_CACHE_SETS - 1);
        return MAC_PATHS.with(|cell| {
            let mut cache = cell.borrow_mut();
            let MacPathCache { sets, next } = &mut *cache;
            if sets.is_empty() {
                *sets = (0..MAC_PATH_CACHE_SETS).map(|_| [None, None]).collect();
            }
            let pair = &mut sets[set];
            if let Some(entry) = pair[0].as_ref().filter(|e| e.hash == hash && e.text.as_ref() == text) {
                return entry.rows.clone();
            }
            if let Some(entry) = pair[1].as_ref().filter(|e| e.hash == hash && e.text.as_ref() == text) {
                return entry.rows.clone();
            }
            let built = data
                .with_prefix(build_mac_rows)
                .flatten()
                .map(|rows| {
                    if rows.is_empty() {
                        PathRows::Empty
                    } else {
                        PathRows::Shared(std::sync::Arc::from(rows))
                    }
                });
            let way = if pair[0].is_none() {
                0
            } else if pair[1].is_none() {
                1
            } else {
                let pick = ((*next >> set) & 1) as usize;
                *next ^= 1_u64 << set;
                pick
            };
            let entry = pair[way].insert(CachedMacPath { hash, text: text.into(), rows: built });
            entry.rows.clone()
        });
    }
    data.with_prefix(build_mac_rows).flatten().map(|rows| {
        if rows.is_empty() { PathRows::Empty } else { PathRows::Owned(rows) }
    })
}

#[cfg(test)]
fn mac_path(data: Outline<'_>) -> Option<Vec<[f64; 7]>> {
    mac_path_rows(data).map(|rows| rows.as_slice().to_vec())
}

fn read_shimmer_band(
    gradient: Value,
    values: loom_runtime::values::Values<'_>,
    theme: &loom_runtime::display::Theme,
) -> Option<([f64; 4], [f64; 4], [f64; 4], f64, f64, Option<[f64; 2]>, [f64; 2], bool, bool)> {
    let Value::Record(record) = gradient else { return None };
    let (keys, fields) = values.record(record).ok()?;
    let find = |name: &str| {
        keys.iter()
            .zip(fields)
            .find_map(|(&k, &v)| (values.string(k).ok() == Some(name)).then_some(v))
    };
    let Value::String(kind) = find("type")? else { return None };
    if values.string(kind).ok()? != "shimmer" {
        return None;
    }
    let Value::List(range) = find("colors")? else { return None };
    let items = values.list(range).ok()?;
    if items.len() < 2 {
        return None;
    }
    let resolve = |value: Value| -> [f64; 4] {
        match value {
            Value::String(id) => values
                .string(id)
                .ok()
                .and_then(|name| theme.resolve_color(name))
                .unwrap_or([0.; 4]),
            _ => [0.; 4],
        }
    };
    let base = resolve(items[0]);
    let shine = resolve(items[1]);
    let fill = if items.len() > 2 { resolve(items[2]) } else { base };
    let vertical = find("vertical").and_then(|v| values.truth(v).ok()).unwrap_or(false);
    let is_static = find("static").and_then(|v| values.truth(v).ok()).unwrap_or(false);
    let number = |name: &str| find(name).and_then(|v| values.double(v)).filter(|v| !v.is_nan());
    let band = number("band").unwrap_or(if vertical { 250. } else { 320. }).max(1.);
    let duration = number("duration").unwrap_or(if is_static { 0.7 } else { 1.5 }).max(0.05);
    let pair = |name: &str| -> Option<[Option<f64>; 2]> {
        let Value::List(r) = find(name)? else { return None };
        let list = values.list(r).ok()?;
        (list.len() == 2).then(|| [values.double(list[0]), values.double(list[1])])
    };
    let area = match pair("within") {
        Some([Some(w), Some(h)]) if w > 0. && h > 0. => Some([w.min(16384.), h.min(16384.)]),
        _ => None,
    };
    let origin = pair("at").map_or([0.; 2], |at| {
        at.map(|v| v.filter(|n| n.is_finite()).unwrap_or(0.))
    });
    Some((base, shine, fill, band, duration, area, origin, vertical, is_static))
}

pub(crate) fn uniform_radius(radii: [f64; 4]) -> Option<f64> {
    let mut value = 0.;
    for r in radii {
        if r > 0. {
            if value > 0. && r != value {
                return None;
            }
            value = r;
        }
    }
    Some(value)
}

const RESIZE_FROM_BOTTOM: u32 = 1 << 10;
const BOTTOM_CONTENT: u32 = 1 << 12;
const TILED_TEXT: u32 = 1 << 12;
const SHAPED_TEXT: u32 = 1 << 7;
const ANIMATED_TEXT: u32 = 1 << 11;
const FIXED_LETTERS: u32 = 1 << 16;
const FIXED_DIGITS: u32 = 1 << 17;
const SLIDING_TEXT: u32 = 1 << 18;
const STREAM_TEXT: u32 = 1 << 20;
const SMOOTHED_TEXT: u32 = 1 << 19;
const CHANGING_TEXT: u32 = 1 << 13;
const LIFT_ROOT: u64 = u64::MAX - 130;
const LOWER_ROOT: u64 = u64::MAX;
const UPPER_ROOT: u64 = u64::MAX - 1;
const ROOTS: [u64; 3] = [0, LOWER_ROOT, UPPER_ROOT];
pub(crate) const MOST_ROUTES: usize = 64;
const LAYER_BLUR: u32 = 2;
const PINNED: u32 = 43;
pub(super) const DISPLACEMENT: u32 = 44;
const GLASS_GROUP: u32 = 46;
const FIN_CYCLE: u32 = 47;
const ROTATING_ARC: u32 = 48;
const ARC_ROW: f64 = 9.;
const VECTOR_BITMAP: u32 = 49;
const HELD: u32 = 50;
const CAPTURE: u32 = 51;
const PIN_SCROLL: u32 = 52;
const THUMB_LENS: u32 = 53;
const SCENE: u32 = 54;
const THUMB_SHOWN: u32 = 1;
const THUMB_SURFACE: u32 = 2;
const THUMB_CLOSES: u32 = 4;
const LIST_CONTENT: u32 = 1 << 22;
const SCROLL_THUMB: u32 = 1 << 21;
const PROGRESS_FILL: u32 = 1 << 30;
const PROTECTED: u32 = 1 << 31;
const ROW_PIN: u16 = 292;
const BORDER_SIDES: u16 = 110;

#[derive(Default)]
struct LayerKeys {
    session: Option<u64>,
    planes: bool,
    pins: bool,
    sides: bool,
}

pub(crate) fn name(list: &[loom_runtime::session::Instance], at: usize) -> u32 {
    const PLACES: u32 = 12;
    let row = |at: usize| {
        let mut found = None;
        let mut next = Some(at as u32);
        for _ in 0..=list.len() {
            let Some(item) = next.and_then(|at| list.get(at as usize)) else { break };
            found = item.row_index.or(found);
            next = item.parent;
        }
        found
    };
    let own = row(at);
    let before = (0..at).filter(|&other| list[other].node == list[at].node && row(other) == own).count() as u32;
    own.map_or(0, |row| row.wrapping_add(1) << PLACES) | before & ((1 << PLACES) - 1)
}

fn is_root(id: u64) -> bool {
    id == 0 || id >= LIFT_ROOT
}

fn roots(routes: usize) -> impl Iterator<Item = u64> {
    ROOTS.into_iter().chain((1..=2 * routes as u64).map(|index| UPPER_ROOT - index))
}

#[derive(Default)]
struct Planes {
    rule: loom_render::planes::Planes,
    copies: Map<(usize, usize), Option<usize>>,
}

impl Planes {
    fn under(
        &mut self,
        tree: &mut Tree,
        groups: &[(usize, usize, usize)],
        plane: usize,
        reserve: &mut impl FnMut(u64, u32) -> Option<(Place, u64)>,
    ) -> Option<Option<usize>> {
        let mut place = Some(plane);
        for &(_, group, _) in &groups[1..] {
            let Some(under) = place else { break };
            place = if let Some(&known) = self.copies.get(&(group, plane)) {
                known
            } else {
                let source = &tree.nodes.get(group)?.1;
                let copy = Self::copy(&source.style).map(|style| Node {
                    identity: source.identity,
                    instance: source.instance,
                    operands: source.operands.clone(),
                    looped: source.looped.clone(),
                    style,
                    ..Node::default()
                });
                let made = if let Some(copy) = copy {
                    let (found, id) = reserve(copy.identity, copy.style.kind + 1000 * plane as u32)?;
                    tree.add(id, copy, found);
                    tree.push_child(under, id)?;
                    Some(tree.nodes.len() - 1)
                } else {
                    None
                };
                self.copies.insert((group, plane), made);
                made
            };
        }
        Some(place)
    }

    fn copy(style: &Style) -> Option<Style> {
        let mut style = style.clone();
        match style.kind {
            3 | 7 => {
                style = Style { kind: 5, frame: style.frame, ..Style::default() };
                style.args[0] = 1.;
            }
            4 if style.flags & 512 == 0 => {
                style.flags &= !(2 | 64);
                style.color = [0.; 4];
                style.args = [0.; 6];
            }
            4 | 5 | 6 | 8 | 14 | 24 | CAPTURE => {}
            _ => return None,
        }
        Some(style)
    }
}

const COPY_SHIFT: u32 = 32;
const MOST_COPIES: u32 = (1 << 15) - 1;
const PROTECTED_PICTURE: u64 = (MOST_COPIES as u64 + 1) << COPY_SHIFT;

#[derive(Default)]
struct Copies {
    open: Vec<(usize, u32)>,
    last: Option<(u32, usize, u32)>,
}

impl Copies {
    fn at(&mut self, index: usize) -> u32 {
        while self.open.last().is_some_and(|copy| copy.0 <= index) {
            self.open.pop();
        }
        self.open.last().map_or(0, |copy| copy.1)
    }

    fn open(&mut self, element: u32, start: usize, end: usize) {
        let outer = self.at(start);
        let number = match self.last {
            Some((same, stop, number)) if same == element && stop == start => number + 1,
            _ => 1,
        };
        self.last = Some((element, end, number));
        self.open.push((end, outer.wrapping_mul(1021).wrapping_add(number) & MOST_COPIES));
    }
}

#[derive(Default)]
struct Pins<'a> {
    held: &'a [u64],
    known: Map<u32, Option<u32>>,
    open: Option<(u32, usize)>,
}

impl Pins<'_> {
    fn of(&mut self, session: &loom_runtime::session::Session<'_>, instance: u32, path: &mut Vec<u32>) -> Option<u32> {
        let mut next = Some(instance);
        let mut pin = None;
        while let Some(index) = next.filter(|_| path.len() <= session.instances().len()) {
            if let Some(&known) = self.known.get(&index) {
                pin = known;
                break;
            }
            let Some(item) = session.instances().get(index as usize) else { break };
            path.push(index);
            let props = item.properties.slice(session.properties()).unwrap_or_default();
            let last = props.iter().rev().find(|p| p.action.is_none() && p.key == ROW_PIN);
            if last.is_some_and(|p| p.value != Value::Null) || self.held.contains(&item.identity.0) {
                pin = Some(index);
                break;
            }
            next = item.parent;
        }
        self.known.extend(path.drain(..).map(|index| (index, pin)));
        pin
    }
}

fn linear(value: f64) -> f64 {
    let size = value.abs();
    (if size <= 0.04045 { size / 12.92 } else { ((size + 0.055) / 1.055).powf(2.4) }).copysign(value)
}

fn shader_sources<'a>(s: &'a Snapshot<'_, '_>, scene: &'a loom_runtime::display::Scene) -> impl Iterator<Item = u64> + 'a {
    scene.shaders.iter().flat_map(|shader| shader.textures.iter().flatten()).filter_map(|texture| {
        let loom_runtime::display::TextureSource::Element(name) = &texture.source else { return None };
        let source = s.layout.instance(loom_runtime::controls::field_capture::texture_source(s, u32::MAX, name)?)?;
        let is_pinned = Pins::default().of(s.session, source, &mut Vec::new()).is_some();
        Some(s.session.instances().get(source as usize)?.identity.0).filter(|_| !is_pinned)
    })
}

fn within_instance(
    instances: &[loom_runtime::session::Instance],
    mut child: u32,
    ancestor: u32,
) -> bool {
    let mut depth = 0;
    while depth <= instances.len() {
        if child == ancestor {
            return true;
        }
        let Some(parent) = instances.get(child as usize).and_then(|item| item.parent) else {
            return false;
        };
        child = parent;
        depth += 1;
    }
    false
}

fn shadow_group_end(
    commands: &[loom_runtime::display::Command],
    instances: &[loom_runtime::session::Instance],
    start: usize,
    limit: usize,
    ancestor: u32,
) -> usize {
    let mut at = start;
    while at < limit {
        let cmd = &commands[at];
        if !within_instance(instances, cmd.instance, ancestor) {
            break;
        }
        at = match cmd.step {
            Step::Group { end, .. } => (end as usize).min(limit).max(at + 1),
            _ => at + 1,
        };
    }
    at
}

struct OwnBlur {
    at: usize,
    end: Option<usize>,
    opacity: f64,
    turn: Option<Affine>,
    shadow: Option<([f64; 2], f64, [f64; 4])>,
}

struct GroupedPanel {
    tier: usize,
    frame: [f64; 4],
    press: [f64; 5],
    opacity: f64,
}

fn grouped_panel(tree: &Tree, groups: &[(usize, usize, usize)], parent: usize, owner: usize, first: usize, container: Option<usize>,
                 mut frame: [f64; 4], spacing: f64, pressed: impl Fn(u32) -> Option<f64>) -> Option<GroupedPanel> {
    let mut press = [0.; 5];
    let mut opacity = 1.;
    if parent != owner {
        if groups.last()?.1 != parent { return None; }
        let at = groups.iter().rposition(|g| g.1 == owner)?;
        for &(_, layer, _) in groups[at + 1..].iter().rev() {
            let node = &tree.nodes[layer].1;
            let t = node.style.args;
            if node.looped.is_some() && node.style.flags & 4 == 0 { return None; }
            if node.style.kind == 5 && spacing > 0. {
                opacity *= t[0];
                continue;
            }
            if node.style.kind != 6 { return None; }
            if node.style.flags & 4 != 0 {
                let [x, y, ..] = node.style.frame;
                let (across, down) = (frame[0] + frame[2] / 2. - x, frame[1] + frame[3] / 2. - y);
                let [wide, dx, dy, tall, _] = if press[0] == 0. { [1., 0., 0., 1., 0.] } else { press };
                press = [t[0] * wide, (t[0] - 1.) * across + t[4] + t[0] * dx, (t[3] - 1.) * down + t[5] + t[3] * dy, t[3] * tall, pressed(node.instance)?];
            } else {
                if t[..4] != [1., 0., 0., 1.] { return None; }
                frame[0] += t[4];
                frame[1] += t[5];
            }
        }
    }
    let mut tier = 0;
    if spacing == 0. {
        let [left, top, width, height] = frame;
        let target = loom_glass::Rect::new(left, top, width, height);
        let group = container.map(|at| (tree.nodes[at].0, tree.nodes[at].1.style.frame));
        for (_, node) in &tree.nodes[first..] {
            let style = &node.style;
            if matches!(style.kind, GLASS_GROUP | 6) { continue; }
            let [mut x, mut y, w, h] = style.frame;
            if style.kind == 40 {
                x += style.inner[0];
                y += style.inner[1];
            }
            if style.kind == 40 && let Some((parent, origin)) = group && style.radii[3] == parent as f64 {
                let placed = loom_glass::Rect::new(x + origin[0], y + origin[1], w, h);
                tier = tier.max(glass_group::above(((style.flags >> glass::TIER) & 3) as usize, placed, target, spacing));
                if tier >= glass_group::TIER_LIMIT { break; }
            } else if w > 0. && h > 0. && x < left + width && y < top + height && x + w > left && y + h > top {
                tier = glass_group::TIER_LIMIT;
                break;
            }
        }
    }
    Some(GroupedPanel { frame, press, opacity, tier })
}

fn local_transform([a, b, c, d, tx, ty]: [f64; 6], x: f64, y: f64) -> [f64; 6] {
    let local = |v: f64| (v * 1e6).round() / 1e6;
    [a, b, c, d, local(tx + x * a + y * c - x), local(ty + x * b + y * d - y)]
}

fn artwork_frame(commands: &[loom_runtime::display::Command], instance: u32) -> Option<Frame> {
    let mut frame = None;
    for cmd in commands {
        let next = match cmd.step {
            Step::Group { effect: Effect::Opacity(_) | Effect::Blur(_), .. } if cmd.instance == instance => continue,
            Step::Fill { shell, .. } | Step::Shade { shell, .. } | Step::Border { shell, .. } => shell.frame,
            Step::Path { frame, .. } => frame,
            Step::Content(op) => op.frame(),
            _ => return None,
        };
        if frame.replace(next).is_some_and(|previous| previous != next) {
            return None;
        }
    }
    frame
}

fn plain_blur(cmd: &loom_runtime::display::Command) -> Option<Shell> {
    match cmd.step {
        Step::Backdrop { shell, filter } if filter.plate().is_none() && filter.fade().is_none() => Some(shell),
        _ => None,
    }
}

fn own_blur(commands: &[loom_runtime::display::Command], start: usize) -> Option<OwnBlur> {
    let mut found = OwnBlur { at: start, end: None, opacity: 1., turn: None, shadow: None };
    let mut cast = None;
    loop {
        let cmd = commands.get(found.at).filter(|cmd| cmd.instance == commands[start].instance)?;
        match cmd.step {
            Step::Group { effect, end } if cast.is_none() && found.end.is_none_or(|known| known == end as usize) => {
                match effect {
                    Effect::Opacity(opacity) => found.opacity *= opacity,
                    Effect::Transform(turn) if found.turn.is_none() => found.turn = Some(turn),
                    _ => return None,
                }
                found.end = Some(end as usize);
            }
            Step::Shadow { shell, offset, radius, color } if cast.is_none() => {
                cast = Some(shell);
                found.shadow = Some((offset, radius, color));
            }
            _ => return plain_blur(cmd).filter(|&shell| cast.is_none_or(|cast| cast == shell)).map(|_| found),
        }
        found.at += 1;
    }
}

fn mixed(mode: Mixing, props: &[EvaluatedProperty], values: Values<'_>) -> Option<(u32, String)> {
    Some(match mode {
        Mixing::DestinationOut => (0, "destinationOut".into()),
        Mixing::Copy => (0, "copy".into()),
        Mixing::SourceOut => (1, "CISourceOutCompositing".into()),
        Mixing::Mode { linear, .. } => {
            let blend = props
                .iter()
                .rev()
                .find(|p| p.key == 86 && p.action.is_none())?;
            let Value::String(id) = blend.value else {
                return None;
            };
            let name = values.string(id).ok()?;
            if linear {
                let (first, rest) = name.split_at_checked(1)?;
                (
                    1,
                    format!("CI{}{rest}BlendMode", first.to_ascii_uppercase()),
                )
            } else {
                (0, name.into())
            }
        }
    })
}

fn report_recovery(page: &str, message: &str) {
    eprintln!("{page}\t{message}");
}

impl Presenter {
    fn collect(
        &mut self,
        s: Snapshot<'_, '_>,
        scale: f64,
        command: &mut Option<(usize, u32, u32)>,
    ) -> Option<Tree> {
        self.collect_frame(s, scale, command, None)
    }

    fn collect_frame(
        &mut self,
        s: Snapshot<'_, '_>,
        scale: f64,
        command: &mut Option<(usize, u32, u32)>,
        mut labels: Option<&mut crate::page::ControlResources<'_>>,
    ) -> Option<Tree> {
        #[cfg(test)]
        COLLECTED.set(COLLECTED.get() + 1);
        self.failures.begin(&s);
        let (size, grid) = s.display.surface()?;
        let scene = s.layout.native_display_scene(s.display, &mut self.scene)?;
        let mut masked = Set::default();
        const MASK: u16 = 79;
        if scene.missing.iter().any(|&(_, key)| key == MASK) {
            masked.extend(scene.missing.iter().filter_map(|&(element, key)| (key == MASK).then_some(element)));
            for cmd in &scene.commands {
                if matches!(cmd.step, Step::Group { effect: Effect::Mask { kind: MaskKind::Sweep | MaskKind::Shimmer, .. }, .. }) {
                    masked.remove(&cmd.element);
                }
            }
        }
        self.pictures.leaves_files = !self.files.enabled;
        if !self.in_panel && self.pictures.prepare_with_sprites(&s, scale, false, |instance, factor| {
            if self.files.enabled { self.panels.texture(&s, instance, factor) } else { Ok(None) }
        }, |name| self.files.sprites.get(name).cloned(), |_| Ok(None)).is_err() {
            self.reason = "3D scene picture unavailable".into();
        }
        let metrics = loom_motion::scale::InterfaceScale { factor: grid.factor, backing: grid.backing };
        let canvas = Frame {
            x: 0.,
            y: 0.,
            width: size.width,
            height: size.height,
        };
        let mut tree = std::mem::take(&mut self.spare);
        tree.viewport_effects = !scene.viewport_gradients.is_empty();
        let lift = scene.lifted.map(|_| ROOTS.len() + self.routes.len() * 2);
        for (index, id) in roots(self.routes.len()).chain(lift.map(|_| LIFT_ROOT)).enumerate() {
            let (key, before) = self.previous.root(index);
            tree.add(id, Node::default(), (key, before.filter(|&at| self.previous.nodes[at].0 == id)));
        }
        if self.keys.session != Some(s.session_id) {
            self.keys = LayerKeys { session: Some(s.session_id), ..LayerKeys::default() };
            for property in &s.session.document().tree.properties {
                match property.key {
                    key if loom_render::planes::splits(key) => self.keys.planes = true,
                    ROW_PIN => self.keys.pins = true,
                    BORDER_SIDES => self.keys.sides = true,
                    _ => {}
                }
            }
        }
        let held: Vec<_> = shader_sources(&s, scene).collect();
        #[cfg(test)]
        let held = [self.held.as_slice(), &held].concat();
        let has_pins = self.keys.pins || !held.is_empty();
        let lifted = crate::page::lifted(&s);
        let has_planes = self.keys.planes || !lifted.is_empty();
        let mut path = if has_planes || has_pins || !self.routes.is_empty() {
            Vec::with_capacity(s.session.instances().len() + 1)
        } else {
            Vec::new()
        };
        let mut planes = Planes { rule: loom_render::planes::Planes::new(self.routes.clone(), if self.raises_in_scrolls { loom_render::planes::Raised::InScrolls } else { loom_render::planes::Raised::OutsideScrolls }), ..Planes::default() };
        planes.rule.lifted = lifted;
        let mut pin_scroll: Option<(usize, usize, usize)> = None;
        let mut pins = Pins { held: &held, ..Pins::default() };
        let mut groups = std::mem::take(&mut self.groups);
        self.media_fades.clear();
        groups.clear();
        groups.push((scene.commands.len(), 0usize, 0usize));
        self.counts.begin();
        self.charts.begin();
        let mut near = tree.nodes.len();
        let mut all = std::mem::take(&mut self.by_place);
        self.looks.begin(&s);
        let mut copies = Copies::default();
        let protected = std::cell::Cell::new(false);
        let mut capture_end = 0;
        let mut reserve = |identity: u64, kind: u32| -> Option<(Place, u64)> {
            let kind = if protected.get() { kind | PROTECTED } else { kind };
            let key = (identity, kind, self.counts.next(identity, kind));
            let before = self.previous.find(key, near, &mut all);
            let id = if let Some(at) = before {
                near = at + 1;
                self.previous.nodes[at].0
            } else {
                self.next = self.next.checked_add(1)?;
                self.next
            };
            Some(((key, before), id))
        };
        let mut stencil_starts = Map::default();
        let initial = self.stamp.is_none_or(|stamp| stamp.0 != s.session_id);
        let track_underlays = if initial { self.keys.sides } else { !self.previous.underlays.is_empty() };
        let mut first_child = std::mem::take(&mut self.first_child);
        let mut text_reveal = None;
        let mut clip_fill = None;
        let mut clip_opacity: Option<(usize, f64)> = None;
        let mut fill_opacity: Option<(usize, f64)> = None;
        let mut absorbed = Set::default();
        let mut toggle_shadow: Option<(usize, [f64; 6])> = None;
        let mut dust_budget = particles::PIXEL_BUDGET;
        let mut shimmer_done = Set::default();
        let mut native_controls = Set::default();
        let page = PagePaint::new(s.session);
        let mut containers = Vec::with_capacity(scene.glass_groups.len());
        let glass: Map<usize, _> = if scene.allows_lenses() { scene.glass.as_slice() } else { &[] }
            .iter()
            .map(|(range, style)| (range.start as usize, ((range.start + range.count) as usize, style)))
            .collect();
        let mut raster_pixels = 16usize << 20;
        let mut painted = 0;
        let mut blurred = None;
        let mut last_blur = 0;
        let mut around_blurs = Set::default();
        for (at, cmd) in scene.commands.iter().enumerate().filter(|(_, cmd)| plain_blur(cmd).is_some()) {
            last_blur = at;
            let parent = |id: u32| s.session.instances().get(id as usize).and_then(|item| item.parent);
            let mut around = parent(cmd.instance);
            while let Some(instance) = around.filter(|&instance| around_blurs.insert(instance)) {
                around = parent(instance);
            }
        }
        let mut marks = std::mem::take(&mut self.marks);
        let marked = if scene.exits.sources.is_empty() { 0 } else { scene.body() };
        let blank = Tree::default();
        let known = if initial { &blank } else { &self.previous };
        let slid = slide::Slid::of(self.slide.as_ref(), &self.inside);
        let mut leaving = leaving::Leaving::of(scene, known, &slid, if self.keys.planes || s.layout.lifts_over_media && s.session.document().has_media() || !self.routes.is_empty() { tree.nodes.len() } else { 1 });
        let failure = std::cell::Cell::new("invalid display operands");
        let prepare_panel = |node: &mut Node, before: Option<&Node>, labels: Option<&mut crate::page::ControlResources<'_>>| {
            if node.style.kind == DISPLACEMENT && let Some(old) = before {
                node.style.radii = old.style.radii;
            }
            if let Some(labels) = labels
                && before.is_none_or(|n| n.look != node.look || n.resource != node.resource || n.operands != node.operands
                    || n.instance != node.instance && !node.keeps_its_look() || matches!(n.style.change(&node.style), Change::Look))
            {
                let bytes = crate::page::host::panel(&s, node.instance, &mut node.style, before.map(|n| &n.style))?;
                node.resource_instance = labels.keep(bytes)?;
            }
            Some(())
        };
        let close_group = |at: usize, tree: &mut Tree, labels: Option<&mut crate::page::ControlResources<'_>>| {
            if tree.nodes.get(at)?.1.style.kind == DISPLACEMENT {
                let before = known.before(tree, at);
                prepare_panel(&mut tree.nodes[at].1, before, labels)?;
            }
            Some(())
        };
        let mut draw = |i: usize, cmd: &loom_runtime::display::Command, omitted: bool| -> Option<()> {
            if marked > 0 && i <= marked {
                marks.push(tree.nodes.len() as u32);
            }
            if leaving.waits(i) {
                leaving.open(i, false, &mut tree, &mut planes, &groups, canvas, &mut reserve, &stencil_starts)?;
            }
            let letters;
            let (mut field, mut is_wordless) = (None, false);
            let (cmd, shown_letters) = if let Step::Letters { text, copy, frame, color, align } = cmd.step {
                letters = loom_runtime::display::Command { step: Step::Content(Op::Text { frame, color, align }), ..*cmd };
                (&letters, Some((scene.letters.get(text as usize)?, copy)))
            } else if let Step::Control { kind: Kind::TextField, frame } = cmd.step
                && labels.as_ref().is_some_and(|l| l.direct)
            {
                use loom_runtime::{controls::field_label::FieldLabel, display::DisplayLayer};
                let layer = DisplayLayer { instance: cmd.instance, element: cmd.element, frame, clip: canvas, opacity: 1., ops: 0 };
                let label = if s.layout.hosted_fields.contains(&cmd.element) { None } else { FieldLabel::read(s.layout, s.session, &layer).ok()? };
                if let Some(mut label) = label {
                    let identity = s.session.instances().get(cmd.instance as usize).map(|node| node.identity);
                    if let Some(window) = s.layout.field_window.as_ref().filter(|window| Some(window.identity) == identity) { show_window(&mut label, window); }
                    if s.layout.fields.aligns_by_writing_direction { set_hint_beside_caret(&mut label); }
                    letters = loom_runtime::display::Command { step: Step::Content(label.text_op()), ..*cmd };
                    field = Some(label);
                    (&letters, None)
                } else {
                    is_wordless = true;
                    (cmd, None)
                }
            } else {
                (cmd, None)
            };
            while groups.last().is_some_and(|p| p.0 == i) {
                close_group(groups.pop()?.1, &mut tree, labels.as_deref_mut())?;
            }
            protected.set(i < capture_end);
            if leaving.waits(i) {
                leaving.open(i, true, &mut tree, &mut planes, &groups, canvas, &mut reserve, &stencil_starts)?;
            }
            let copy = u64::from(copies.at(i)) << COPY_SHIFT;
            if omitted || is_wordless || i < painted || absorbed.remove(&i) {
                return Some(());
            }
            if !masked.is_empty() {
                let mut element = cmd.element;
                while element != loom_runtime::layout::tree::NIL {
                    if masked.contains(&element) { return None; }
                    element = s.layout.layout.tree.nodes.get(element as usize)?.parent;
                }
            }
            if matches!(cmd.step, Step::Shadow { .. } | Step::Group { .. })
                && let Some(own) = own_blur(&scene.commands, i)
                && (i..own.at).all(|at| scene.loop_at(at).is_none())
            {
                painted = own.at;
                blurred = Some(own);
                return Some(());
            }
            let mut panel = match cmd.step {
                Step::Backdrop { shell, filter } if filter.plate().is_some() || filter.fade().is_some() => {
                    Some(shell)
                }
                _ => None,
            };
            let surface = glass.get(&i);
            if let Some(&(end, _)) = surface {
                painted = end;
                panel = scene.commands[i..end].iter().find_map(|c| match c.step {
                    Step::Fill { shell, .. } => Some(shell),
                    _ => None,
                });
            }
            let &(_, mut parent, mut plane) = groups.last()?;
            if !protected.get() && scene.lifted == Some(i) {
                plane = lift?;
                parent = plane;
            } else if !protected.get() && Some(plane) != lift && (!self.routes.is_empty() || (plane == 0 && has_planes)) {
                let inside = std::mem::replace(&mut plane, planes.rule.of(s.session, cmd.instance, &mut path));
                if plane >= ROOTS.len() && plane != inside {
                    parent = plane;
                } else if plane != 0 && inside == 0 {
                    if let Some(place) = planes.under(&mut tree, &groups, plane, &mut reserve)? {
                        parent = place;
                    } else {
                        plane = 0;
                    }
                }
            }
            pins.open = pins.open.filter(|open| i < open.1);
            if has_pins && pins.open.is_none() && let Some(pin) = pins.of(s.session, cmd.instance, &mut path) {
                let mut end = i + 1;
                while scene.commands.get(end).is_some_and(|next| pins.of(s.session, next.instance, &mut path) == Some(pin)) {
                    end += 1;
                }
                pins.open = Some((pin, end));
                let owner = s.session.instances().get(pin as usize)?;
                let kind = if held.contains(&owner.identity.0) { HELD } else { PINNED };
                if kind == PINNED {
                    let carrier = if let Some((previous, container, stop)) = pin_scroll
                        && previous == parent && stop == i && stencil_starts.get(&parent) != Some(&i)
                    {
                        container
                    } else {
                        let (found, id) = reserve(owner.identity.0, PIN_SCROLL)?;
                        let mut style = Style { kind: PIN_SCROLL, ..Style::default() };
                        style.rect(canvas);
                        let container = tree.nodes.len();
                        tree.add(id, Node { identity: owner.identity.0, instance: pin, style, ..Node::default() }, found);
                        tree.push_child(parent, id)?;
                        if stencil_starts.get(&parent).is_some_and(|&start| i < start) {
                            tree.nodes[parent].1.style.args[0] += 1.;
                        }
                        container
                    };
                    pin_scroll = Some((parent, carrier, end));
                    parent = carrier;
                }
                let mut style = Style { kind, ..Style::default() };
                style.rect(snapped(frame_on_page(&s.layout.layout.tree, s.layout.element(pin as usize)?), scale));
                style.args = [f64::from(owner.node.0), f64::from(name(s.session.instances(), pin as usize)), 0., 0., 0., 0.];
                let holder = Node { identity: owner.identity.0, instance: pin, style, ..Node::default() };
                let (found, id) = reserve(holder.identity, holder.style.kind)?;
                tree.add(id, holder, found);
                tree.push_child(parent, id)?;
                if stencil_starts.get(&parent).is_some_and(|&start| i < start) {
                    tree.nodes[parent].1.style.args[0] += 1.;
                }
                parent = tree.nodes.len() - 1;
                groups.push((end, parent, plane));
            }
            while let Some(&(range, _)) = scene.glass_groups.get(containers.len()) {
                if range.start as usize > i { break; }
                let root = groups.last()?.1;
                containers.push((root, tree.nodes.get(root)?.1.children.len(), tree.nodes.len(), None));
            }
            let item = s.session.instances().get(cmd.instance as usize)?;
            debug_assert_eq!(item.identity.0 >> COPY_SHIFT, 0);
            let mut node = Node {
                identity: item.identity.0 | copy,
                instance: cmd.instance,
                ..Node::default()
            };
            let elem_node = s.layout.layout.tree.nodes.get(cmd.element as usize);
            let moves = s.layout.moves(cmd.element);
            let snap_own = !moves
                && elem_node.is_some_and(|n| {
                    !s.layout
                        .layout
                        .tree
                        .style(cmd.element)
                        .has(loom_runtime::layout::style::flag::FRACTIONAL)
                        && !matches!(
                            n.kind,
                            Kind::Toggle
                                | Kind::Slider
                                | Kind::StepSlider
                                | Kind::Progress
                                | Kind::Segments
                                | Kind::RadialProgress
                                | Kind::InfiniteProgress
                                | Kind::Spinner
                                | Kind::FireTimer
                                | Kind::Chart
                                | Kind::ChartPreview
                                | Kind::ChartLegend
                                | Kind::PieChart
                                | Kind::VoiceBlob
                                | Kind::GlassWave
                                | Kind::Particles
                        )
                });
            let own_sizes = elem_node.map(|n| {
                let pad = s.layout.insets(cmd.element);
                (
                    (n.frame.width, n.frame.height),
                    (
                        (n.frame.width - pad.horizontal()).max(0.),
                        (n.frame.height - pad.vertical()).max(0.),
                    ),
                )
            });
            let snap_frame = |frame: Frame| {
                let owns = own_sizes.is_some_and(|((ow, oh), (iw, ih))| {
                    ((frame.width - ow).abs() < 1e-6 && (frame.height - oh).abs() < 1e-6)
                        || ((frame.width - iw).abs() < 1e-6 && (frame.height - ih).abs() < 1e-6)
                });
                if snap_own && owns {
                    snapped(frame, scale)
                } else {
                    frame
                }
            };
            let pivot_shift = |command: usize| {
                let (Some([x, y]), Some(((width, height), _))) = (scene.known_turn_origin(command), own_sizes) else {
                    return [0.; 2];
                };
                let frame = Frame { x, y, width, height };
                let [from, to] = [frame, snap_frame(frame)].map(|frame| s.layout.pivot(cmd.element, frame));
                [to[0] - from[0], to[1] - from[1]]
            };
            let props = item.properties.slice(s.session.properties())?;
            let prop_value = |key: u16| {
                props
                    .iter()
                    .rev()
                    .find(|p| p.action.is_none() && p.key == key)
                    .map_or(Value::Null, |p| p.value)
            };
            let [mut corners_prop, mut radius_prop, mut shadow_prop, mut shimmer_prop, mut snap_prop, mut hard_prop] = [Value::Null; 6];
            for prop in props.iter().filter(|p| p.action.is_none()) {
                match prop.key {
                    19 => radius_prop = prop.value,
                    23 => shadow_prop = prop.value,
                    75 => shimmer_prop = prop.value,
                    109 => corners_prop = prop.value,
                    150 => hard_prop = prop.value,
                    loom_runtime::layout::style::key::PIXEL_SNAP => snap_prop = prop.value,
                    _ => {}
                }
            }
            let corner_radius_prop = s
                .session
                .values()
                .double(radius_prop)
                .filter(|r| r.is_finite() && *r > 0.);
            let corner_curve = || -> Option<&str> {
                let Value::Record(record) = corners_prop else { return None };
                let values = s.session.values();
                let (keys, fields) = values.record(record).ok()?;
                keys.iter()
                    .zip(fields)
                    .find_map(|(&k, &v)| match (values.string(k), v) {
                        (Ok("curve"), Value::String(id)) => values.string(id).ok(),
                        _ => None,
                    })
            };
            let curve = corner_curve();
            let path_corners = curve == Some("path");
            let drawn_corners = curve == Some("drawn");
            let snap_shell = |mut shell: Shell| {
                let next = snap_frame(shell.frame);
                let snapped_box = next != shell.frame;
                if snapped_box {
                    shell.frame = next;
                }
                let half = 0.5 * shell.frame.width.min(shell.frame.height).max(0.);
                if item.kind == Kind::TextField as u8
                    && !matches!(corners_prop, Value::Record(_))
                    && let Some(r) = corner_radius_prop
                {
                    shell.radii = [r; 4];
                } else if snapped_box {
                    if item.kind == Kind::Circle as u8 {
                        shell.radii = [half; 4];
                    } else if !matches!(corners_prop, Value::Record(_)) {
                        if let Some(r) = corner_radius_prop {
                            shell.radii = [r.min(half); 4];
                        } else {
                            shell.radii = shell.radii.map(|r| r.min(half));
                        }
                    } else if !path_corners {
                        shell.radii = shell.radii.map(|r| r.min(half));
                    }
                }
                shell
            };
            let native_radius = |shell: Shell| {
                (!drawn_corners)
                    .then(|| uniform_radius(shell.radii))
                    .flatten()
                    .filter(|&r| !(path_corners && r > 0.))
            };
            let has_shadow = s
                .session
                .values()
                .double(shadow_prop)
                .is_some_and(|v| v.is_finite() && v > 0.);
            let hard_edges = || s.session.values().truth(hard_prop).ok();
            let box_edges = || -> Option<(bool, bool)> {
                let press = s.session.values().double(prop_value(81));
                let hard = hard_edges()? || press.is_some_and(|v| v.is_finite() && v != 1.);
                let clip = s.session.values().truth(prop_value(42)).ok()? && !has_shadow;
                Some((hard, clip))
            };
            let mut clipped_fill = |style: &mut Style, shell: Shell, color, hard: bool, edge: usize| {
                style.kind = 4;
                style.shell(snap_shell(shell));
                style.flags |= 2 | u32::from(hard) << 2;
                style.color = color;
                if native_radius(shell).is_some()
                    && let Some(next) = scene.commands.get(edge)
                    && next.instance == cmd.instance
                    && let Step::Border { shell: panel, stroke } = next.step
                    && panel == shell && stroke.dash.count == 0 && stroke.trim.is_none()
                {
                    style.args[0] = metrics.stroke(stroke.width);
                    style.args[1..5].copy_from_slice(&stroke.color);
                    absorbed.insert(edge);
                }
            };
            let shimmer_band = read_shimmer_band(shimmer_prop, s.session.values(), &s.layout.theme);
            let slider_vertical = item.kind == Kind::Slider as u8
                && s.session.values().truth(prop_value(188)).unwrap_or(false);
            let slider_line = item.kind == Kind::Slider as u8
                && !slider_vertical
                && s.session.values().double(prop_value(119)).is_some_and(|v| v.is_finite());
            let slider_linear = slider_line && prop_value(169) != Value::Null;
            let emit_shimmer = |style: &mut Style, operands: &mut Vec<f64>, shell: Shell| {
                let Some((base, shine, fill, band, duration, area, origin, vertical, is_static)) = shimmer_band else {
                    return false;
                };
                let shell = snap_shell(shell);
                let [aw, ah] = area.unwrap_or([shell.frame.width, shell.frame.height]);
                style.kind = 34;
                style.shell(shell);
                style.flags |= (u32::from(vertical) << 1)
                    | (u32::from(is_static) << 2)
                    | (u32::from(path_corners) << 3);
                style.color = base;
                style.args = [band, duration, aw, ah, origin[0], scale];
                operands.extend([
                    origin[1], shine[0], shine[1], shine[2], shine[3], fill[0], fill[1], fill[2], fill[3],
                ]);
                true
            };
            let style = &mut node.style;
            style.rect(canvas);
            let (paint, picker_clip) = if item.kind == Kind::ColorPicker as u8 {
                picker_paint(scene, i).unwrap_or((cmd.step, None))
            } else {
                (cmd.step, None)
            };
            let mut viewport_fill = None;
            let mut gradient_clip = if let Some(clip) = picker_clip {
                if clip.frame.width <= 0. || clip.frame.height <= 0. {
                    return Some(());
                }
                Some((clip, box_edges()?.0))
            } else {
                None
            };
            let mut shape_fill = None;
            let mut thumb_lens = None;
            let mut end = None;
            let chart_sweep = match cmd.step {
                Step::Shade { shell, .. } if item.kind == Kind::Chart as u8 =>
                    own_sizes.and_then(|(size, _)| s.layout.chart_sweep(cmd.element, shell.frame, size)),
                _ => None,
            };
            match paint {
                Step::Letters { .. } => return Some(()),
                Step::RowLabel { label, frame } => row_label(&mut node, scene.row_labels.get(label as usize)?, frame, scale, s.resources),
                Step::Control { kind: Kind::Particles, .. } if s.layout.draws_particles(cmd.element) => return Some(()),
                Step::Dust { specks, frame, opacity } => {
                    if !particles::dust(&mut node, frame, scale, opacity, specks.slice(&scene.specks)?, &mut dust_budget) {
                        return Some(());
                    }
                }
                Step::Spark { art, spot: [x, y], scale: factor, side, tint, color } => {
                    let size = side * factor;
                    if !(0.0..=1e7).contains(&size) || size == 0. {
                        return Some(());
                    }
                    style.rect(Frame { x: x - size / 2., y: y - size / 2., width: size, height: size });
                    style.color = color;
                    if let Some(art) = art {
                        style.kind = particles::IMAGE;
                        style.flags = u32::from(tint.is_some());
                        style.args[0] = factor / scale;
                        node.name = scene.arts.get(art as usize)?.to_string();
                        node.resource = s.resources;
                    } else {
                        style.kind = 28;
                        style.radii = [size / 2.; 4];
                    }
                }
                _ if surface.is_some() && item.kind == Kind::Segments as u8 => return Some(()),
                _ if panel.is_some() => {
                    style.kind = 40;
                    style.rect(snap_frame(panel?.frame));
                    style.resize(s.layout.bottom_resize(cmd.element));
                    if style.flags & RESIZE_FROM_BOTTOM != 0 {
                        node.operands = tree.take_operands();
                        node.operands.extend(style.color);
                    }
                    if let Some((_, glass)) = surface {
                        glass::configure(style, glass, corner_radius_prop, prop_value(87), s.session.values(), &s.layout.theme,
                            labels.as_ref().is_some_and(|host| host.hosts_glass));
                    } else if let Step::Backdrop { filter, .. } = cmd.step {
                        glass::material(style, prop_value(87), s.session.values(), s.layout.theme.dark, filter.tint);
                        if let Some(fade) = filter.fade() {
                            style.args[..4].copy_from_slice(&[filter.blur, fade.edge.min(style.frame[3]), f64::from(fade.rises), scale]);
                        }
                    }
                    node.resource = s.resources;
                    if let Some((_, glass)) = surface
                        && let Some(index) = scene.hosted_glass_group(s.session, s.layout, i, glass)
                        && let Some((owner, start, first, container)) = containers.get_mut(index)
                        && let Some(placed) = grouped_panel(&tree, &groups, parent, *owner, *first, *container, style.frame, scene.glass_groups[index].1,
                            |at| Some(s.layout.pressed_pose(s.layout.element(at as usize)?)?.1))
                    {
                        if placed.tier == glass_group::TIER_LIMIT {
                            style.inner = [placed.frame[0] - style.frame[0], placed.frame[1] - style.frame[1]];
                        } else {
                            style.frame = placed.frame;
                            let [across, x, y, down, motion] = placed.press;
                            style.args[..5].copy_from_slice(&[across, x, y, 1. - placed.opacity, down]);
                            style.radii[2] = motion;
                            parent = *owner;
                            let (instance, frame) = scene.glass_group_hosts[index];
                            let frame = snapped(frame, scale);
                            parent = if let Some(at) = *container {
                                at
                            } else {
                                let identity = s.session.instances().get(instance as usize)?.identity.0 | copy;
                                let (place, id) = reserve(identity, GLASS_GROUP)?;
                                let spacing = scene.glass_groups[index].1;
                                let mut host = glass_host(identity, instance, s.resources, frame, spacing);
                                if let Some(old) = place.1.map(|at| &self.previous.nodes[at].1.style)
                                    && old.args[0] == spacing
                                {
                                    let current = loom_glass::Rect::new(0., 0., old.args[1], old.frame[3]);
                                    let next = loom_glass::Rect::new(0., 0., frame.width, frame.height);
                                    host.style.args[1] = glass_group::retained_width(current, next, spacing);
                                    host.style.args[2] = old.args[2];
                                }
                                let at = tree.nodes.len();
                                tree.add(id, host, place);
                                let owner = &mut tree.nodes[parent].1;
                                owner.children.insert(*start, id);
                                if stencil_starts.get(&parent).is_some_and(|&start| i < start) {
                                    owner.style.args[0] += 1.;
                                }
                                *container = Some(at);
                                at
                            };
                            style.frame[0] -= frame.x;
                            style.frame[1] -= frame.y;
                            let (group_id, host) = &mut tree.nodes[parent];
                            host.style.args[2] = host.style.args[2].max((placed.tier + 1) as f64);
                            style.flags |= (placed.tier as u32) << glass::TIER;
                            style.radii[3] = *group_id as f64;
                            if host.style.args[0] > 0. { style.flags |= glass::BLENDS; }
                            node.look = host.style.args[0].to_bits();
                            let [x, y, w, h] = style.frame;
                            host.style.args[1] = glass_group::fitting_width(host.style.args[1],
                                loom_glass::Rect::new(0., 0., frame.width, frame.height), loom_glass::Rect::new(x, y, w, h));
                        }
                    }
                }
                Step::Path { frame, .. }
                | Step::Content(Op::Picture { frame, .. })
                | Step::Fill { shell: Shell { frame, .. }, .. }
                    if !self.direct_controls && item.kind == Kind::RadialProgress as u8 && s.layout.meter_needs_host(cmd.element) =>
                {
                    if !native_controls.insert(cmd.element) {
                        return Some(());
                    }
                    let control_frame = own_sizes.map_or(frame, |((ow, oh), _)| Frame {
                        x: frame.x,
                        y: frame.y,
                        width: ow,
                        height: oh,
                    });
                    let place = if !moves
                        && !s.layout.layout.tree.style(cmd.element).has(loom_runtime::layout::style::flag::FRACTIONAL)
                    {
                        snapped(control_frame, scale)
                    } else {
                        control_frame
                    };
                    style.control(place, item.kind);
                    node.resource = s.resources;
                }
                Step::Content(Op::Picture { .. }) if item.kind == Kind::RadialProgress as u8 => {
                    style.kind = 5;
                    style.rect(canvas);
                    style.args[0] = 1.;
                    node.children = tree.take_children();
                    for icon in scene.control_icons(cmd.element) {
                        let Some(size) = labels.as_deref_mut().and_then(|host| host.icon(&icon.name)) else { continue };
                        let frame = icon.frame(size);
                        if !(frame.width > 0. && frame.height > 0. && frame.width <= 1e7 && frame.height <= 1e7) { continue; }
                        let mut image = Node {
                            identity: node.identity, instance: cmd.instance, name: icon.name.to_string(),
                            resource: s.resources, ..Node::default()
                        };
                        image.style.kind = particles::IMAGE;
                        image.style.rect(frame);
                        image.style.flags = 2;
                        image.style.color[3] = icon.opacity;
                        let (place, id) = reserve(node.identity, image.style.kind)?;
                        tree.add(id, image, place);
                        node.children.push(id);
                    }
                }
                Step::Path { .. }
                    if item.kind == Kind::PieChart as u8
                        && scene.commands[i + 1..groups.last()?.0]
                            .iter()
                            .take_while(|next| next.instance == cmd.instance)
                            .any(|next| matches!(next.step, Step::Control { kind: Kind::PieChart, .. })) =>
                {
                    return Some(());
                }
                Step::Shade { .. } if chart_sweep.is_some() => {
                    let sweep = chart_sweep?;
                    let channel = sweep.channel;
                    style.kind = 33;
                    style.flags = 3;
                    style.rect(snap_frame(sweep.frame));
                    style.radii = [0., 0.5, 1., sweep.duration];
                    style.color = [sweep.base, sweep.shine, sweep.base, 1.];
                    style.args = [-1., -0.5, 0., 1., 1.5, 2.];
                    node.children = tree.take_children();
                    for part in &scene.commands[i..] {
                        let Step::Shade { shell, .. } = part.step else { break };
                        if part.instance != cmd.instance { break; }
                        let mut fill = Style {
                            kind: 28,
                            color: [channel, channel, channel, 1.],
                            ..Style::default()
                        };
                        fill.shell(shell);
                        let (place, id) = reserve(node.identity, fill.kind)?;
                        tree.add(id, Node { style: fill, identity: node.identity, instance: cmd.instance, ..Node::default() }, place);
                        node.children.push(id);
                    }
                    painted = painted.max(i + node.children.len());
                }
                Step::Fill { shell, .. } if shimmer_band.is_some() => {
                    if !shimmer_done.insert(cmd.element) {
                        return Some(());
                    }
                    emit_shimmer(style, &mut node.operands, shell);
                }
                Step::Shade { shell, .. } if shimmer_band.is_some() => {
                    if !shimmer_done.insert(cmd.element) {
                        return Some(());
                    }
                    emit_shimmer(style, &mut node.operands, shell);
                }
                Step::Group { effect: Effect::Clip(shell), end: stop }
                    if item.kind == Kind::ColorPicker as u8
                        && shell.radii == [0.; 4]
                        && shell.frame.width * scale <= 2048.
                        && shell.frame.height * scale <= 2048.
                        && scene.commands[i + 1..stop as usize].iter().all(|c| {
                            c.element == cmd.element && matches!(c.step, Step::Path { frame, .. } if frame == shell.frame)
                        }) =>
                {
                    return Some(());
                }
                Step::Group { effect: Effect::Clip(_), end: stop }
                    if shimmer_band.is_some()
                        && (i + 1..stop as usize).all(|k| {
                            scene.commands.get(k).is_some_and(|c| {
                                c.element == cmd.element && matches!(c.step, Step::Shade { .. })
                            })
                        }) =>
                {
                    return Some(());
                }
                Step::Backdrop { shell, filter } => {
                    let shell = snap_shell(shell);
                    style.kind = 23;
                    style.shell(shell);
                    if drawn_corners {
                        style.radii = [0.; 4];
                    }
                    if path_corners {
                        style.flags |= 8;
                    }
                    style.args[..3].copy_from_slice(&[
                        filter.blur,
                        filter.saturation,
                        filter.brightness,
                    ]);
                    if let Some(own) = blurred.take() {
                        if let Some((offset, radius, color)) = own.shadow {
                            style.color = color;
                            style.args[3..].copy_from_slice(&[offset[0], offset[1], radius]);
                        }
                        if own.end.is_some() {
                            let Frame { x, y, .. } = shell.frame;
                            let t = own.turn.unwrap_or(Affine { a: 1., b: 0., c: 0., d: 1., tx: 0., ty: 0. });
                            let still = |v: f64| (v * 1e6).round() / 1e6;
                            let tx = still(t.a * x + t.c * y + t.tx - x);
                            let ty = still(t.b * x + t.d * y + t.ty - y);
                            node.operands.extend([own.opacity, t.a, t.b, t.c, t.d, tx, ty]);
                        }
                        end = own.end;
                    }
                }
                Step::Shade { shell, gradient } => {
                    let shell = snap_shell(shell);
                    use loom_runtime::display::{GradientShape, Shape};
                    let source = scene.gradients.get(gradient as usize)?;
                    let mut stops = tree.take_stops();
                    let binding = if source.stops.count == 0 { s.layout.gradient_space(cmd.element) } else { None };
                    let shape = if binding.is_some() {
                        Shape::Axial { start: [0.5, 0.], end: [0.5, 1.] }
                    } else if let Some((shape, rows)) = s.layout.gradient_paint(cmd.element, &mut stops) {
                        if !rows.is_empty() {
                            style.args[5] = stops.len() as f64;
                            node.path = PathRows::Owned(rows);
                        }
                        node.stops = stops;
                        shape
                    } else {
                        stops.extend(
                            source
                                .stops
                                .slice(&scene.stops)?
                                .iter()
                                .map(|&(at, [r, g, b, a])| [at, r, g, b, a]),
                        );
                        node.stops = stops;
                        let (w, h) = (shell.frame.width, shell.frame.height);
                        match source.shape {
                            GradientShape::Linear { angle } => {
                                let (dy, dx) = (angle - 90.).to_radians().sin_cos();
                                if s.layout.has_wallpaper(cmd.element) {
                                    let (start, end) = wallpaper_axis([w, h], [dx, dy], &mut node.stops)?;
                                    Shape::Axial { start, end }
                                } else {
                                    let half = (dx.abs() * w + dy.abs() * h) / 2.;
                                    let (x, y) = (half * dx / w, half * dy / h);
                                    Shape::Axial {
                                        start: [0.5 - x, 0.5 - y],
                                        end: [0.5 + x, 0.5 + y],
                                    }
                                }
                            }
                            GradientShape::Radial {
                                center: [x, y],
                                radius: [rx, ry],
                            } => Shape::Radial {
                                start: [x / w, y / h],
                                end: [(x + rx) / w, (y + ry) / h],
                            },
                            GradientShape::Conic { center, angle } => {
                                Shape::Conic { center, angle }
                            }
                        }
                    };
                    let (kind, start, end) = match shape {
                        Shape::Axial { start, end } => (15, start, end),
                        Shape::Radial { start, end } => (16, start, end),
                        Shape::Conic { center, angle } => (
                            17,
                            center,
                            [center[0] + angle.cos() / 2., center[1] + angle.sin() / 2.],
                        ),
                    };
                    if native_radius(shell).is_some_and(|r| r > 0.) {
                        let (hard, clip) = box_edges()?;
                        if clip {
                            gradient_clip = Some((shell, hard));
                        }
                    }
                    style.kind = kind;
                    if kind == 15 && s.layout.has_wallpaper(cmd.element) {
                        style.args[4] = 9.;
                    }
                    style.shell(shell);
                    if path_corners {
                        style.flags |= 8;
                    }
                    if let Some((name, samples, at)) = binding {
                        node.name = name.to_owned();
                        style.flags |= 2 | (u32::from(at.is_some()) << 2);
                        style.args[4] = samples as f64;
                        if let Ok(at) = scene.viewport_gradients.binary_search_by_key(&gradient, |&(index, _)| index) {
                            style.args[4] = scene.viewport_gradients[at].1 as f64;
                            let mut holder = Style { kind: 5, ..Style::default() };
                            holder.args[0] = 1.;
                            holder.frame[..2].copy_from_slice(&tree.nodes.get(parent)?.1.style.frame[..2]);
                            viewport_fill = Some((holder, String::new()));
                        }
                        style.args[5] = at.unwrap_or_default();
                    }
                    style.args[..4].copy_from_slice(&[start[0], start[1], end[0], end[1]]);
                }
                Step::Pixels {
                    shell,
                    picture,
                    frame,
                } => {
                    let image = scene.pixels.get(picture as usize)?;
                    let expected = (image.width as usize)
                        .checked_mul(image.height as usize)?
                        .checked_mul(4)?;
                    if expected == 0 || expected != image.bgra.len() {
                        return None;
                    }
                    style.kind = 22;
                    style.shell(shell);
                    style.args = [
                        f64::from(image.width),
                        f64::from(image.height),
                        frame.x - shell.frame.x,
                        frame.y - shell.frame.y,
                        frame.width,
                        frame.height,
                    ];
                    node.pixels = Some(image.clone());
                }
                Step::Fill { shell, color } if item.kind == Kind::Toggle as u8
                    && shell.radii.iter().all(|&radius| radius == shell.radii[0]) =>
                {
                    let (on, pressed, animated, _) = scene.switch_pose(item.identity).unwrap_or_default();
                    let state = u32::from(on) | u32::from(pressed) << 1 | u32::from(animated) << 2;
                    if let Some((_, mut shadow)) = toggle_shadow.take().filter(|(index, _)| *index == i) {
                        if color[3] > 0. {
                            shadow[3] = (shadow[3] / color[3]).min(1.);
                        }
                        style.args = shadow;
                        style.flags = 16 | state;
                        let track = scene.commands[..i].iter().rev().take(2).find_map(|below| match below.step {
                            Step::Fill { shell, .. } if below.instance == cmd.instance => Some(shell.frame),
                            _ => None,
                        });
                        let raised = scene.raised_switches.iter().find(|look| look.command as usize + 1 == i);
                        if let (Some(look), Some(track)) = (raised, track) {
                            let glass = look.glass;
                            let rise = track.height / 10.;
                            let canvas = Frame { y: track.y - rise, height: track.height + 2. * rise, ..track };
                            style.flags |= 32;
                            style.args[4] = glass.opacity;
                            let lens = [glass.frame.x - canvas.x, glass.frame.y - canvas.y, glass.frame.width, glass.frame.height, glass.lift, scale];
                            thumb_lens = Some((canvas, lens));
                        }
                    } else if scene.commands.get(i + 1).is_some_and(|next| {
                        next.instance == cmd.instance && matches!(next.step, Step::Shadow { .. })
                    }) {
                        style.flags = 8 | state;
                    }
                    style.kind = 30;
                    style.rect(shell.frame);
                    style.color = color;
                    style.radii = shell.radii;
                    if let Some((plan, _)) = scene.loop_at(i) {
                        node.looped = Some(Box::new((plan.clone(), LoopPart::Fill)));
                    }
                }
                Step::Fill { shell, color }
                    if slider_line
                        && !slider_linear
                        && (shell.frame.width - shell.frame.height).abs() < 1e-6
                        && shell.radii.iter().all(|&r| (r - shell.frame.width * 0.5).abs() < 1e-6)
                        && scene.commands.get(i + 1).is_some_and(|next| {
                            next.instance == cmd.instance
                                && matches!(
                                    next.step,
                                    Step::Fill { shell: disc, .. }
                                        if (disc.frame.x - (shell.frame.x + 1.)).abs() < 1e-6
                                            && (disc.frame.y - (shell.frame.y + 1.)).abs() < 1e-6
                                            && (disc.frame.width - (shell.frame.width - 2.)).abs() < 1e-6
                                            && (disc.frame.height - (shell.frame.height - 2.)).abs() < 1e-6
                                )
                        }) =>
                {
                    let Step::Fill { color: disc_color, .. } = scene.commands[i + 1].step else {
                        return None;
                    };
                    style.kind = 35;
                    style.rect(shell.frame);
                    style.color = color;
                    style.args[..4].copy_from_slice(&disc_color);
                    style.args[5] = scale;
                    absorbed.insert(i + 1);
                }
                Step::Fill { shell, color }
                    if item.kind == Kind::ColorPicker as u8 && shell.radii[0] > 0. && shell.frame.width == shell.frame.height =>
                {
                    let radius = shell.radii[0];
                    let at = |v: f64| (v * scale).floor() / scale;
                    let x = at(shell.frame.x);
                    let y = at(shell.frame.y);
                    let center = [shell.frame.x - x + radius, shell.frame.y - y + radius];
                    style.kind = VECTOR_BITMAP;
                    style.rect(Frame { x, y, width: shell.frame.width + 1., height: shell.frame.height + 1. });
                    style.flags = 4;
                    style.color = color;
                    style.args[5] = scale;
                    node.path = PathRows::Owned(vec![
                        [ARC_ROW, center[0], center[1], radius, 0., std::f64::consts::TAU, 0.],
                        [4., 0., 0., 0., 0., 0., 0.],
                    ]);
                }
                Step::Fill { shell, color } if scene.loop_at(i).is_some_and(|(track, _)| track.has(LoopPart::Fill)) => {
                    style.kind = 28;
                    style.shell(shell);
                    style.color = color;
                    node.looped = Some(Box::new((scene.loop_at(i)?.0.clone(), LoopPart::Fill)));
                    if let Some((_, a)) = fill_opacity.take().filter(|(index, _)| *index == i) {
                        style.flags |= 64;
                        style.args[0] = a;
                    }
                }
                Step::Fill { shell, color } => {
                    if item.kind == Kind::CodeField as u8
                        && color == s.layout.theme.token("surface")
                        && shell.radii == [10.; 4]
                        && shell.smooth
                        && scene.commands[i + 1..groups.last()?.0]
                            .iter()
                            .take_while(|next| next.instance == cmd.instance)
                            .any(|next| matches!(next.step, Step::Control { kind: Kind::CodeField, .. }))
                    {
                        return Some(());
                    }
                    let holder = last_blur > i
                        && around_blurs.contains(&cmd.instance)
                        && native_radius(shell).is_some()
                        && !scene.commands.get(i + 1).is_some_and(|next| {
                            next.instance == cmd.instance && matches!(next.step, Step::Group { effect: Effect::Clip(_), .. })
                        });
                    if holder {
                        style.kind = 4;
                        style.shell(snap_shell(shell));
                        style.flags |= 2 | 32;
                        style.color = color;
                        end = Some(shadow_group_end(&scene.commands, s.session.instances(), i + 1, groups.last()?.0, cmd.instance));
                    } else if drawn_corners || (item.kind == Kind::ColorPicker as u8 && shell.radii[0] > 0.) {
                        let hard = box_edges()?.0;
                        if scene.commands.get(i + 1).is_some_and(|next| {
                            next.instance == cmd.instance
                                && matches!(next.step, Step::Group { effect: Effect::Clip(clip), .. } if clip == shell)
                        }) {
                            clip_fill = Some((i + 1, color, hard));
                            return Some(());
                        }
                        style.kind = 28;
                        style.shell(snap_shell(shell));
                        style.flags = 16 | u32::from(hard) << 1;
                        style.color = color;
                        style.args[5] = scale;
                        if let Some((_, a)) = fill_opacity.take().filter(|(index, _)| *index == i) {
                            style.flags |= 64;
                            style.args[0] = a;
                        }
                    } else {
                        let native = native_radius(shell);
                        let (hard, clip) = if native.is_some_and(|r| r > 0.) {
                            box_edges()?
                        } else {
                            (hard_edges()?, false)
                        };
                        if scene.commands.get(i + 1).is_some_and(|next| {
                            next.instance == cmd.instance
                                && matches!(next.step, Step::Group { effect: Effect::Clip(clip), .. } if clip == shell)
                        }) {
                            clip_fill = Some((i + 1, color, hard));
                            return Some(());
                        }
                        if (clip || slider_line) && item.kind != Kind::SearchField as u8 {
                            let mut placed = shell;
                            if slider_line {
                                placed.smooth = true;
                            }
                            clipped_fill(style, placed, color, hard || slider_linear, i + 1);
                            if placed.smooth {
                                style.flags |= 1;
                            }
                            if slider_line
                                && !slider_linear
                                && tree.nodes.get(parent).is_none_or(|(_, owner)| owner.instance != cmd.instance)
                            {
                                let accent = match prop_value(50) {
                                    Value::String(id) => s
                                        .session
                                        .values()
                                        .string(id)
                                        .ok()
                                        .and_then(|name| s.layout.theme.resolve_color(name)),
                                    _ => None,
                                }
                                .unwrap_or_else(|| s.layout.theme.token("accent"));
                                let zero = Shell { frame: Frame { width: 0., ..placed.frame }, ..placed };
                                shape_fill = Some((4, zero, accent, 2));
                            }
                            if let Some((_, a)) = fill_opacity.take().filter(|(index, _)| *index == i) {
                                style.flags |= 64;
                                style.args[5] = a;
                            }
                        } else {
                            let mut placed = snap_shell(shell);
                            if slider_line
                                || (slider_vertical && (placed.frame.width - placed.frame.height).abs() > 1e-6)
                            {
                                placed.smooth = true;
                            }
                            style.kind = if native.is_some() { 28 } else { 1 };
                            style.shell(placed);
                            style.flags |= u32::from(hard || slider_linear) << 1;
                            style.color = color;
                            if style.kind == 28
                                && let Some((_, a)) = fill_opacity.take().filter(|(index, _)| *index == i)
                            {
                                style.flags |= 64;
                                style.args[0] = a;
                            }
                        }
                    }
                }
                Step::Border { shell, stroke } => {
                    if stroke.dash.count != 0 || stroke.trim.is_some() {
                        failure.set("unsupported dashed or trimmed border");
                        return None;
                    }
                    let shell = snap_shell(shell);
                    style.kind = if native_radius(shell).is_some() { 31 } else { 2 };
                    if let Some((track, _)) = scene.loop_at(i).filter(|(track, _)| track.has(LoopPart::Border)) {
                        node.looped = Some(Box::new((track.clone(), LoopPart::Border)));
                    }
                    style.shell(shell);
                    style.color = stroke.color;
                    style.args[0] = metrics.stroke(stroke.width);
                    if style.kind == 31 && box_edges()?.0 {
                        style.flags |= 2;
                    }
                    if style.kind == 31
                        && let Some((_, a)) = fill_opacity.take().filter(|(index, _)| *index == i)
                    {
                        style.flags |= 64;
                        style.args[1] = a;
                    }
                }
                Step::Shadow { shell, color, offset, radius }
                    if item.kind == Kind::Slider as u8
                        && color[..3] == [0.; 3]
                        && shell.frame.width == shell.frame.height
                        && shell.radii.iter().all(|r| *r == shell.frame.width / 2.)
                        && let Some(next) = scene.commands.get(i + 1)
                        && next.instance == cmd.instance
                        && let Step::Fill { shell: fill, color: ink } = next.step
                        && fill == shell =>
                {
                    if !slider_vertical && !slider_line
                        && s.session.values().double(prop_value(202)) == Some(shell.frame.width)
                        && let Some(track) = scene.commands[..i].iter().rev().take(3)
                            .take_while(|c| c.instance == cmd.instance)
                            .filter_map(|c| match c.step {
                                Step::Fill { shell, .. } if shell.frame.height == 2. => Some(shell.frame),
                                _ => None,
                            }).last()
                    {
                        let d = shell.frame.width;
                        let left = track.x - d / 2.;
                        let right = track.x + track.width + d / 2.;
                        let pixel = (shell.frame.x - left) * scale;
                        let shift = (pixel.fract() * 16.).round() / 16.;
                        let x = left + pixel.floor() / scale - 3.;
                        let width = d + 6. + 1. / scale;
                        style.kind = 35;
                        style.flags = 1;
                        style.rect(Frame { x, y: shell.frame.y - 3., width, height: d + 6. });
                        style.color = ink;
                        style.args = [d, shift, (left - x).max(0.), (x + width - right).max(0.), 0., scale];
                        absorbed.insert(i + 1);
                    } else {
                        style.kind = 30;
                        style.shell(shell);
                        style.color = ink;
                        style.args[..4].copy_from_slice(&[offset[0], offset[1], radius, color[3]]);
                        absorbed.insert(i + 1);
                        if slider_vertical
                            && let Some(ring) = scene.commands.get(i + 2)
                            && ring.instance == cmd.instance
                            && let Step::Border { shell: edge, stroke } = ring.step
                            && edge == shell && stroke.dash.count == 0 && stroke.trim.is_none()
                        {
                            style.args[4] = metrics.stroke(stroke.width);
                            style.radii = stroke.color;
                            absorbed.insert(i + 2);
                        }
                    }
                }
                Step::Shadow {
                    shell,
                    color,
                    offset,
                    radius,
                } => {
                    if item.kind == Kind::Toggle as u8
                        && color[..3] == [0.; 3]
                        && shell.radii.iter().all(|&radius| radius == shell.radii[0])
                        && scene.commands.get(i + 1).is_some_and(|next| {
                            next.instance == cmd.instance
                                && matches!(next.step, Step::Fill { shell: fill, .. } if fill == shell)
                        })
                    {
                        toggle_shadow = Some((i + 1, [offset[0], -offset[1], radius, color[3], 0., 0.]));
                        return Some(());
                    }
                    style.kind = 3;
                    style.shell(snap_shell(shell));
                    if matches!(corners_prop, Value::Record(_)) && item.kind != Kind::Circle as u8 {
                        style.flags |= 2;
                    }
                    style.color = color;
                    style.args[..3].copy_from_slice(&[offset[0], offset[1], radius]);
                    let stop = shadow_group_end(
                        &scene.commands,
                        s.session.instances(),
                        i + 1,
                        groups.last()?.0,
                        cmd.instance,
                    );
                    if stop > i + 1 {
                        end = Some(stop);
                    }
                }
                Step::Shader { shell, shader }
                | Step::Group { effect: Effect::Shader { shell, shader }, .. } => {
                    let program = scene.shaders.get(shader as usize)?;
                    style.kind = if let Step::Group { end: stop, .. } = cmd.step {
                        end = Some(stop as usize);
                        41
                    } else {
                        29
                    };
                    style.shell(snap_shell(shell));
                    style.args[5] = scale;
                    node.shade = Some(shades::Shade::new(program));
                    if style.kind == 41 && program.name.as_ref() == "identity"
                        && let [blur] = program.blurs.as_slice()
                    {
                        style.flags |= LAYER_BLUR;
                        style.args[..2].copy_from_slice(&blur.radius.map(f64::from));
                        style.args[2..4].copy_from_slice(&blur.scale.map(f64::from));
                        style.args[4] = f64::from(blur.flags);
                        style.color = blur.within.map(f64::from);
                    } else {
                        node.resource = s.resources;
                        if (style.kind == 41 || item.kind == Kind::Rect as u8) && let Some(labels) = labels.as_deref_mut() {
                            (node.resource_instance, node.look) = labels.shader(s.session, prop_value(135), program)?;
                        }
                        node.name = program.name.to_string();
                    }
                }
                Step::Group { effect, end: stop } => {
                    end = Some(stop as usize);
                    if matches!(effect, Effect::Transform(_) | Effect::Opacity(_) | Effect::Blur(_)) {
                        if matches!(effect, Effect::Opacity(1.0))
                            && let Some([x, y]) = scene.known_turn_origin(i)
                            && let Some(((width, height), _)) = own_sizes
                        {
                            style.rect(snap_frame(Frame { x, y, width, height }));
                        } else if let Some(frame) = artwork_frame(scene.commands.get(i + 1..stop as usize)?, cmd.instance) {
                            style.rect(snap_frame(frame));
                        } else if let Some(((width, height), _)) = own_sizes
                            && matches!(effect, Effect::Transform(_) | Effect::Opacity(_))
                        {
                            let [x, y] = scene.turn_origin(i);
                            style.rect(snap_frame(Frame { x, y, width, height }));
                        }
                    }
                    match effect {
                        Effect::Clip(shell) if scene.loop_at(i).is_some_and(|(track, _)| track.has(LoopPart::Mask)) => {
                            let track = scene.loop_at(i)?.0;
                            style.kind = 4;
                            style.shell(shell);
                            style.flags |= 512;
                            if let Some(start) = track.media_start() {
                                style.args[1..3].copy_from_slice(&[1., start]);
                            }
                            node.looped = Some(Box::new((track.clone(), LoopPart::Mask)));
                        }
                        Effect::Clip(shell) => {
                            let mut placed = snap_shell(shell);
                            if slider_line || slider_vertical {
                                placed.smooth = true;
                            }
                            style.kind = 4;
                            style.shell(placed);
                            style.resize(s.layout.bottom_resize(cmd.element));
                            if let Some((_, color, hard)) = clip_fill.take().filter(|(index, ..)| *index == i) {
                                if drawn_corners {
                                    style.flags = 16 | u32::from(hard) << 2;
                                    style.color = color;
                                    style.args[5] = scale;
                                } else if native_radius(placed).is_some() {
                                    clipped_fill(style, shell, color, hard, stop as usize);
                                    if placed.smooth {
                                        style.flags |= 1;
                                    }
                                } else {
                                    shape_fill = Some((1, placed, color, 0));
                                }
                            } else if drawn_corners {
                                style.radii = [0.; 4];
                                style.flags = 0;
                            } else if native_radius(placed).is_some() {
                                if item.kind == Kind::ColorPicker as u8 && placed.radii[0] > 0. {
                                    style.flags |= 256;
                                    style.args[5] = scale;
                                }
                                if box_edges()?.0 {
                                    style.flags |= 4;
                                }
                                if slider_linear && stop as usize > i + 2
                                    && let Some(next) = scene.commands.get(i + 1)
                                    && next.instance == cmd.instance
                                    && let Step::Fill { shell: bg, color: bg_color } = next.step
                                    && bg == shell
                                {
                                    if bg_color[3] > 0. {
                                        style.flags |= 2;
                                        style.color = bg_color;
                                    }
                                    absorbed.insert(i + 1);
                                }
                                if slider_linear
                                    && let Value::Record(record) = prop_value(169)
                                    && let Ok((keys, fields)) = s.session.values().record(record)
                                    && let Some(fetching) = keys.iter().zip(fields).find_map(|(&k, &v)| {
                                        match (s.session.values().string(k), v) {
                                            (Ok("fetchingColor"), Value::String(id)) => s
                                                .session
                                                .values()
                                                .string(id)
                                                .ok()
                                                .and_then(|name| s.layout.theme.resolve_color(name)),
                                            _ => None,
                                        }
                                    })
                                    && !scene.commands[i + 1..stop as usize].iter().any(|c| {
                                        c.instance == cmd.instance
                                            && matches!(c.step, Step::Fill { shell: f, color } if f != shell && color == fetching)
                                    })
                                {
                                    let zero = Shell { frame: Frame { width: 0., ..placed.frame }, ..placed };
                                    shape_fill = Some((4, zero, fetching, 2 | 4));
                                }
                                if item.kind != Kind::SearchField as u8
                                    && let Some(next) = scene.commands.get(stop as usize)
                                    && next.instance == cmd.instance
                                    && let Step::Border { shell: panel, stroke } = next.step
                                    && panel == shell
                                    && stroke.dash.count == 0
                                    && stroke.trim.is_none()
                                {
                                    style.args[0] = metrics.stroke(stroke.width);
                                    style.args[1..5].copy_from_slice(&stroke.color);
                                    absorbed.insert(stop as usize);
                                }
                            }
                            if path_corners {
                                style.flags |= 8;
                            }
                            if has_shadow && native_radius(placed).is_some() && !drawn_corners {
                                style.flags |= 32;
                            }
                            if let Some((_, a)) = clip_opacity.take().filter(|(index, _)| *index == i) {
                                style.flags |= 64;
                                style.args[5] = a;
                            }
                        }
                        Effect::Capture(frame) => {
                            style.kind = CAPTURE;
                            style.rect(snap_frame(frame));
                            capture_end = capture_end.max(stop as usize);
                        }
                        Effect::Composite(frame) if s.layout.displaces_backdrop(cmd.element) => {
                            style.kind = DISPLACEMENT;
                            style.rect(snap_frame(frame));
                            node.resource = s.resources;
                        }
                        Effect::Composite(_) if scene.container_transition(item.identity, i).is_some() => {
                            use loom_runtime::display::{Edge, SwapMove};
                            let (turn, active) = scene.container_transition(item.identity, i)?;
                            style.kind = 5;
                            style.args[0] = 1.;
                            style.args[1] = f64::from(turn);
                            if let Some((movement, duration, ease)) = active {
                                style.radii[1] = f64::from(!ease);
                                style.radii[2] = match movement {
                                    SwapMove::Push(Edge::Right) => 2.,
                                    SwapMove::Push(Edge::Left) => -2.,
                                    SwapMove::MoveIn(Edge::Bottom) => 3.,
                                    _ => 0.,
                                };
                                style.radii[3] = duration;
                            }
                        }
                        Effect::Composite(_) => {
                            if !self.direct_controls && item.kind == Kind::RadialProgress as u8
                                && let Some((offset, group)) = scene.commands.get(i + 1..stop as usize)?.iter()
                                    .enumerate().find(|(_, part)| matches!(part.step, Step::Group { .. }))
                                && group.element == cmd.element
                                && matches!(group.step, Step::Group { effect: Effect::Mix(Mixing::DestinationOut), end } if end == stop)
                            {
                                absorbed.insert(i + 1 + offset);
                                return Some(());
                            }
                            style.kind = 5;
                            style.args[0] = 1.;
                        }
                        Effect::Opacity(a) if scene.loop_at(i).is_some() => {
                            style.kind = 5;
                            style.args[0] = a;
                            node.looped = Some(Box::new((scene.loop_at(i)?.0.clone(), LoopPart::Fade)));
                        }
                        Effect::Opacity(a) => {
                            let clip_matches_end = |shell: Shell, c_stop: usize| {
                                c_stop == stop as usize
                                    || (c_stop + 1 == stop as usize
                                        && item.kind != Kind::SearchField as u8
                                        && scene.commands.get(c_stop).is_some_and(|next| {
                                            next.instance == cmd.instance
                                                && matches!(next.step, Step::Border { shell: panel, stroke }
                                                    if panel == shell && stroke.dash.count == 0 && stroke.trim.is_none())
                                        }))
                            };
                            let plain_box = shimmer_band.is_none()
                                && !matches!(item.kind, k if k == Kind::Toggle as u8 || k == Kind::CodeField as u8 || k == Kind::RadialProgress as u8);
                            if !drawn_corners
                                && plain_box
                                && let Some(fill_cmd) = scene.commands.get(i + 1)
                                && fill_cmd.instance == cmd.instance
                                && let Step::Fill { shell, .. } = fill_cmd.step
                                && let Some(clip_cmd) = scene.commands.get(i + 2)
                                && clip_cmd.instance == cmd.instance
                                && let Step::Group { effect: Effect::Clip(clip), end: c_stop } = clip_cmd.step
                                && clip == shell
                                && native_radius(snap_shell(shell)).is_some()
                                && clip_matches_end(shell, c_stop as usize)
                            {
                                clip_opacity = Some((i + 2, a));
                                return Some(());
                            }
                            if !drawn_corners
                                && shimmer_band.is_none()
                                && let Some(clip_cmd) = scene.commands.get(i + 1)
                                && clip_cmd.instance == cmd.instance
                                && let Step::Group { effect: Effect::Clip(shell), end: c_stop } = clip_cmd.step
                                && native_radius(snap_shell(shell)).is_some()
                                && clip_matches_end(shell, c_stop as usize)
                            {
                                clip_opacity = Some((i + 1, a));
                                return Some(());
                            }
                            if stop as usize == i + 2
                                && plain_box
                                && let Some(child) = scene.commands.get(i + 1)
                                && matches!(child.step, Step::Control { kind: Kind::Media, .. })
                                && scene.lifted.is_none()
                                && !leaving.waits(stop as usize)
                                && (child.instance == cmd.instance || !has_planes && self.routes.is_empty() && !has_pins)
                            {
                                fill_opacity = Some((i + 1, a));
                                return Some(());
                            }
                            if stop as usize == i + 2
                                && plain_box
                                && let Some(fill_cmd) = scene.commands.get(i + 1)
                                && fill_cmd.instance == cmd.instance
                                && match fill_cmd.step {
                                    Step::Content(Op::Picture { .. }) => item.kind == Kind::Image as u8,
                                    Step::Fill { shell, .. } => {
                                        drawn_corners || native_radius(shell).is_some()
                                    }
                                    Step::Border { shell, stroke } => {
                                        stroke.dash.count == 0
                                            && stroke.trim.is_none()
                                            && native_radius(snap_shell(shell)).is_some()
                                    }
                                    _ => false,
                                }
                            {
                                fill_opacity = Some((i + 1, a));
                                return Some(());
                            }
                            style.kind = 5;
                            style.args[0] = a;
                        }
                        Effect::Transform(t) => {
                            style.kind = 6;
                            style.radii[0] = s.layout.paint(cmd.element).depth;
                            if scene.known_turn_origin(i).is_none() && s.layout.pressed_pose(cmd.element).is_some() {
                                style.flags |= 4;
                            }
                            let [dx, dy] = pivot_shift(i);
                            let t = Affine::moved(-dx, -dy).then(t).then(Affine::moved(dx, dy));
                            style.args = [t.a, t.b, t.c, t.d, t.tx, t.ty];
                            if let Some((turns, [x, y])) = scene.loop_at(i) {
                                let (x, y) = (x + dx, y + dy);
                                let [left, top, width, height] = style.frame;
                                if width > 0. && height > 0. {
                                    style.color[..2].copy_from_slice(&[(x - left) / width, (y - top) / height]);
                                } else {
                                    (style.frame[0], style.frame[1]) = (x, y);
                                }
                                let (id, owner) = &tree.nodes[parent];
                                if owner.style.kind == 4 && owner.style.flags & RESIZE_FROM_BOTTOM != 0
                                    && s.layout.element(owner.instance as usize).is_some_and(|clip| s.layout.bottom_follower(clip, cmd.element))
                                {
                                    style.flags |= RESIZE_FROM_BOTTOM;
                                    style.radii[1] = *id as f64;
                                }
                                node.looped = Some(Box::new((turns.clone(), LoopPart::Turn)));
                            } else if prop_value(85) != Value::Null {
                                let unit = Frame { x: 0., y: 0., width: 1., height: 1. };
                                style.color[..2].copy_from_slice(&s.layout.pivot(cmd.element, unit));
                            }
                            let [x, y, ..] = style.frame;
                            style.args = local_transform(style.args, x, y);
                            if s.layout.has_scroll_path(cmd.element) {
                                tree.viewport_effects = true;
                                if node.looped.is_none() && style.args[..4] == [1., 0., 0., 1.] {
                                    style.shift.copy_from_slice(&style.args[4..]);
                                    style.args[4..].fill(0.);
                                }
                            }
                        }
                        Effect::Shadow {
                            offset,
                            radius,
                            color,
                        } => {
                            style.kind = 7;
                            style.color = color;
                            style.args[..3].copy_from_slice(&[offset[0], offset[1], radius]);
                        }
                        Effect::Blur(r) => {
                            style.kind = 8;
                            style.args[0] = r;
                        }
                        Effect::Mask {
                            kind,
                            bounds,
                            operand,
                            stencil,
                        } => {
                            let bounds = snap_frame(bounds);
                            let material = || -> Option<&str> {
                                let Value::Record(record) = prop_value(87) else { return None };
                                let values = s.session.values();
                                let (keys, fields) = values.record(record).ok()?;
                                let owns_plate = scene.commands.get(i + 1..stop as usize)?.iter()
                                    .take_while(|c| c.instance == cmd.instance)
                                    .any(|c| matches!(c.step, Step::Backdrop { filter, .. } if filter.plate().is_some()));
                                if !owns_plate { return None }
                                Some(keys.iter().zip(fields).find_map(|(&k, &v)| match (values.string(k), v) {
                                    (Ok("edge"), Value::String(id)) => values.string(id).ok(),
                                    _ => None,
                                }).unwrap_or(""))
                            };
                            if matches!(kind, MaskKind::Sweep | MaskKind::Shimmer) {
                                style.moving_mask(bounds, scene.masks.get(operand as usize)?)?;
                            } else if kind == MaskKind::Content {
                                style.kind = 19;
                                style.rect(bounds);
                                stencil_starts.insert(tree.nodes.len(), stencil as usize);
                            } else if let Some(loom_runtime::display::MaskOperand::Path {
                                data,
                                even_odd,
                                outline,
                                trim,
                                stroke,
                                cap,
                                join,
                            }) = scene.masks.get(operand as usize)
                            {
                                style.kind = 21;
                                style.rect(bounds);
                                style.flags = u32::from(*even_odd) << 1;
                                if *stroke > 0. || trim.is_some() {
                                    style.flags |= 8 | (*cap as u32) << 4 | (*join as u32) << 6;
                                    style.radii = [1.; 4];
                                    let [start, end] = trim.unwrap_or([0., 1.]);
                                    style.args = [*stroke, start, end, 0., 0., 0.];
                                } else {
                                    style.flags |= 4;
                                    style.color = [1.; 4];
                                }
                                node.path = mac_path_rows(Outline::Text(data))?;
                                if let Some((line, _)) = scene.loop_at(i) {
                                    let part = if line.has(LoopPart::Mask) && *even_odd && *stroke == 0. {
                                        if let Some(start) = line.media_start() {
                                            style.args[4..].copy_from_slice(&[1., start]);
                                        }
                                        LoopPart::Mask
                                    } else { LoopPart::Line };
                                    node.looped = Some(Box::new((line.clone(), part)));
                                }
                                if !outline.is_empty() {
                                    style.flags |= (*cap as u32) << 4 | (*join as u32) << 6;
                                    node.path.extend(outline.iter().map(|&width| [6., width, 0., 0., 0., 0., 0.]));
                                }
                            } else if let Some(shell) = kind.shell(bounds) {
                                style.kind = 14;
                                style.shell(shell);
                                style.args[5] = if matches!(material(), Some("material" | "layer")) { scale } else { 1. };
                                if let Some(next) = scene.commands.get(i + 1)
                                    && next.instance == cmd.instance
                                    && let Step::Group { effect: Effect::Capture(frame), end } = next.step
                                    && stop == end && bounds == snap_frame(frame)
                                {
                                    style.kind = CAPTURE;
                                    style.flags = 1;
                                    capture_end = capture_end.max(stop as usize);
                                    absorbed.insert(i + 1);
                                }
                            } else if let Some(loom_runtime::display::MaskOperand::Image {
                                name,
                                slice,
                                asset_scale,
                                flip_owner,
                                ..
                            }) = scene.masks.get(operand as usize)
                            {
                                if material().is_some_and(|edge| edge != "layer") { return Some(()) }
                                use std::hash::{DefaultHasher, Hash, Hasher};
                                let mut hasher = DefaultHasher::new();
                                slice.hash(&mut hasher);
                                node.look = hasher.finish();
                                style.kind = 18;
                                style.flags = u32::from(*flip_owner);
                                style.rect(bounds);
                                style.args[0] = f64::from(cmd.element);
                                style.args[1] = asset_scale.unwrap_or(1.);
                                node.resource = s.resources;
                                node.name = name.to_string();
                            } else {
                                failure.set("unsupported mask");
                                return None;
                            }
                        }
                        Effect::Project { matrix, anchor } => {
                            style.kind = 24;
                            let [dx, dy] = pivot_shift(i);
                            style.args[..2].copy_from_slice(&[anchor[0] + dx, anchor[1] + dy]);
                            if node.operands.capacity() == 0 {
                                node.operands = tree.take_operands();
                            }
                            if let Some((track, _)) = scene.loop_at(i) {
                                node.looped = Some(Box::new((track.clone(), LoopPart::Matrix)));
                                style.flags |= 512;
                            } else {
                                node.operands.extend(scene.matrices.get(matrix as usize)?.0);
                            }
                        }
                        Effect::Replicate { copies, frame } => {
                            style.kind = 25;
                            style.rect(frame);
                            style.flags = u32::from(copies.count);
                            style.args = [
                                copies.offset[0],
                                copies.offset[1],
                                copies.rotation,
                                copies.scale,
                                copies.delay,
                                copies.opacity_step,
                            ];
                        }
                        Effect::AlphaFilter(index) => {
                            style.kind = 26;
                            if node.operands.capacity() == 0 {
                                node.operands = tree.take_operands();
                            }
                            for filter in scene.filters.get(index as usize)?.filters() {
                                let stage = match filter {
                                    AlphaFilter::Morphology(radius) => [1., radius, 0., 0., 0., 0.],
                                    AlphaFilter::Blur(radius) => [2., radius, 0., 0., 0., 0.],
                                    AlphaFilter::Matrix { gain, bias, rgb } => {
                                        let [r, g, b] = rgb.map(linear);
                                        [3., gain, bias, r, g, b]
                                    }
                                    AlphaFilter::Clamp => [4., 0., 0., 0., 0., 0.],
                                };
                                node.operands.extend(stage);
                            }
                        }
                        Effect::Replica { transform: t, opacity } => {
                            style.kind = 6;
                            style.args = [t.a, t.b, t.c, t.d, t.tx, t.ty];
                            style.flags = 64;
                            style.color[3] = opacity;
                            copies.open(cmd.element, i, stop as usize);
                            shimmer_done.clear();
                        }
                        Effect::Viewport(_) => return Some(()),
                        Effect::TextReveal { reveal, .. } => {
                            let timing = scene.loop_at(i).and_then(|(track, _)| track.reveal_timing());
                            text_reveal = Some((cmd.instance, reveal, timing));
                            return Some(());
                        }
                        Effect::Shader { .. } => return None,
                        Effect::Mix(mode) => {
                            style.kind = 27;
                            (style.flags, node.name) = mixed(mode, item.properties.slice(s.session.properties())?, s.session.values())?;
                        }
                    }
                }
                Step::Content(op) => {
                    let layer = loom_render::runtime::DisplayLayer {
                        instance: cmd.instance,
                        element: cmd.element,
                        frame: canvas,
                        clip: canvas,
                        opacity: 1.,
                        ops: 0,
                    };
                    if !matches!(op, Op::Text { .. }) {
                        node.resource = s.resources;
                    }
                    let props = item.properties.slice(s.session.properties())?;
                    let last = |key| {
                        props
                            .iter()
                            .rev()
                            .find(|p| p.action.is_none() && p.key == key)
                            .map(|p| p.value)
                            .unwrap_or(Value::Null)
                    };
                    let snap = !moves && snap_prop != Value::Bool(false);
                    let content_frame = |frame| if snap { snapped(frame, scale) } else { frame };
                    let text_frame = |frame| if snap { snapped_text(frame, scale) } else { frame };
                    match op {
                        Op::Text {
                            frame,
                            color,
                            align,
                        } => {
                            style.kind = 9;
                            style.color = color;
                            style.flags = align as u32;
                            if s.layout.is_uncovered(cmd.element) {
                                style.flags |= 1 << 8;
                            }
                            let mut frame = text_frame(frame);
                            if let Some(label) = field.as_mut() {
                                style.rect(frame);
                                node.name = std::mem::take(&mut label.text);
                            } else {
                                let pad = s.layout.insets(cmd.element);
                                let (width, height) = own_sizes
                                    .filter(|_| moves && shown_letters.is_none() && item.kind == Kind::Text as u8)
                                    .map_or((frame.width, frame.height), |(size, _)| size);
                                style.rect(text_frame(Frame {
                                    x: frame.x + pad.leading,
                                    y: frame.y + pad.top,
                                    width: (width - pad.horizontal()).max(0.),
                                    height: (height - pad.vertical()).max(0.),
                                }));
                                node.name = tree.labels.pop().unwrap_or_default();
                            }
                            let spans = match shown_letters {
                                Some((text, copy)) => {
                                    node.instance = crate::page::host::lettered(cmd.instance, copy)?;
                                    node.identity |= u64::from(copy) << 48;
                                    node.name.push_str(text);
                                    Value::Null
                                }
                                None if field.is_some() => Value::Null,
                                None => s.layout.content_into(s.session, cmd.instance, &mut node.name).ok()?,
                            };
                            let values = s.session.values();
                            let mut font = [Value::Null; 4];
                            let (mut shaped, mut simple) = (false, true);
                            for p in props.iter().filter(|p| p.action.is_none()) {
                                if (24..=27).contains(&p.key) { font[usize::from(p.key - 24)] = p.value; }
                                shaped |= matches!(p.key, 11 | 14 | 15 | 26..=28 | 53..=56 | 107 | 108 | 139 | 172 | 216 | 244 | 256 | 271 | 272)
                                    || p.key == 145 && p.value == Value::Bool(true);
                                simple &= matches!(p.key, 0..=28 | 38..=48 | 57 | 111 | 173)
                                    || p.key == 145 && matches!(p.value, Value::Null | Value::Bool(false));
                            }
                            let [role, size, weight_name, limit] = font;
                            let single_line = simple && values.integer(limit) == Some(1) && !node.name.contains(['\r', '\n']);
                            let field_look = field.as_ref().map(|label| (label.align, label.suffix, label.centers_lines));
                            let hint_turns = s.layout.fields.aligns_by_writing_direction && s.layout.layout.tree.n(cmd.element).has(loom_runtime::layout::tree::bit::RTL)
                                && field.as_ref().is_some_and(|label| label.hint && label.align == loom_runtime::layout::style::Align::Start);
                            if field.as_ref().is_some_and(|label| !label.hint) {
                                style.flags |= SMOOTHED_TEXT;
                            }
                            let field_lines = field.and_then(|label| label.lines);
                            style.args[2] = f64::from(field_lines.map_or(single_line, |lines| lines.single_line()));
                            let name = |v| if let Value::String(i) = v { values.string(i).unwrap_or("") } else { "" };
                            let (base, weight) = match labels.as_ref().and_then(|l| l.fonts).and_then(|fonts| fonts.base(name(role))) {
                                Some(font) => (font.size, mac_weight(font.weight)),
                                None => match name(role) {
                                    "largeTitle" => (26., 0.4),
                                    "title" => (20., 0.3),
                                    "title2" => (17., 0.3),
                                    "headline" => (15., 0.3),
                                    "callout" | "subheadline" => (12., 0.),
                                    "caption" => (11., 0.),
                                    "footnote" => (10., 0.),
                                    _ => (13., 0.),
                                },
                            };
                            style.args[0] = values
                                .double(size)
                                .or_else(|| values.double(role))
                                .filter(|v| v.is_finite())
                                .unwrap_or(base)
                                .clamp(1., 200.);
                            style.args[1] = font_weight(name(weight_name), weight);
                            if field_look.is_some() {
                                style.flags |= match last(53) {
                                    Value::Bool(true) => FIXED_LETTERS,
                                    digits if name(digits) == "digits" => FIXED_DIGITS,
                                    _ => 0,
                                };
                            }
                            shaped |= style.args[2] == 0. && frame.height >= 2. * style.args[0] && (node.name.contains(['\r', '\n'])
                                || labels.as_deref_mut().and_then(|host| host.measure(&node.name, style.args[0] as f32, None, None)).is_some_and(|line| line.width > frame.width));
                            if hint_turns && let Some(text) = labels.as_deref_mut()?.measure(&node.name, style.args[0] as f32, None, None) {
                                let shift = (frame.width - 9. - text.width.ceil()).max(0.);
                                (frame.x, frame.width) = (frame.x + shift, frame.width - shift);
                                style.rect(text_frame(frame));
                            }
                            if let Some(lines) = field_lines.filter(|lines| !lines.wraps())
                                && let Some(line) = labels.as_deref_mut()?.measure("A", style.args[0] as f32, None, None)
                                && line.height > 0. && line.height < frame.height
                            {
                                style.rect(text_frame(Frame { y: lines.top(frame, line.height, 0.), height: line.height, ..frame }));
                            }
                            let direct = item.kind == Kind::Text as u8 && labels.as_ref().is_some_and(|host| host.direct);
                            let rich = spans != Value::Null || !matches!(last(67), Value::Null | Value::Bool(false));
                            if rich { node.resource = s.layout.theme.generation(); }
                            apply_uniform_span(style, spans, values, &s.layout.theme);
                            if let Some((_, reveal, timing)) = text_reveal.filter(|(id, ..)| *id == cmd.instance) {
                                let count = node.name.encode_utf16().count();
                                style.flags |= 1 << 14;
                                if let Some([start, duration, reverse, repeats]) = timing {
                                    let (from, to, step) = reveal.steps(count);
                                    style.args[2..5].copy_from_slice(&[-(step as f64), from as f64, to as f64]);
                                    style.radii[1..].copy_from_slice(&[start, duration, repeats]);
                                    style.flags |= u32::from(reverse != 0.) << 15;
                                } else {
                                    let shown = reveal.count(count) as f64;
                                    style.args[2..5].copy_from_slice(&[-1., shown, shown]);
                                }
                            }
                            let transition = last(149);
                            let changes_text = transition != Value::Null;
                            if direct && changes_text && name(transition) == "stream" { style.flags |= STREAM_TEXT; }
                            if changes_text && node.name.is_empty() {
                                style.frame[3] = 0.;
                            }
                            if changes_text && style.flags & (1 << 14) == 0
                                && let Some((movement, duration)) = scene.text_transition(item.identity)
                            {
                                use loom_runtime::display::{Edge, SwapMove};
                                style.radii[2] = match movement {
                                    SwapMove::Push(Edge::Bottom) => 1.,
                                    SwapMove::Push(Edge::Top) => -1.,
                                    _ => 0.,
                                };
                                style.radii[3] = duration;
                            }
                            if let (Some((align, suffix, centers_lines)), Some(resources)) = (field_look, labels.as_deref_mut())
                                && (suffix.is_some() || centers_lines && resources.measure("A", style.args[0] as f32, None, None).is_some_and(|line| line.height < frame.height))
                            {
                                style.flags |= SHAPED_TEXT;
                                node.resource = s.layout.theme.generation();
                                node.resource_instance = resources.keep(crate::page::host::field_text(&s, cmd.instance, &node.name, (align, style.args[2] == 0.), suffix)?)?;
                            }
                            let rolls = last(173) != Value::Null;
                            let roll = if rolls { s.layout.text_roll(cmd.element) } else { None };
                            let counter = !rolls && last(131) != Value::Null && values.truth(last(131)).ok()?;
                            let text_path = s.layout.text_path(cmd.element);
                            if direct && text_path.is_some() {
                                style.flags |= SHAPED_TEXT;
                                node.resource = s.layout.theme.generation();
                                if labels.as_ref().is_some_and(|host| host.reduces_motion) {
                                    node.look ^= 1;
                                }
                            } else if counter || roll.is_some() || shown_letters.is_some() {
                                style.flags |= ANIMATED_TEXT;
                            }
                            if s.layout.slides(cmd.element) {
                                style.flags |= SLIDING_TEXT;
                            }
                            let wraps = style.args[2] <= 0. && style.frame[3] > 2. * style.args[0]
                                && (node.name.len() as f64 * style.args[0] > style.frame[2] || node.name.contains(['\n', '\r']));
                            let still = style.flags & ANIMATED_TEXT == 0 && (rich || (shaped || wraps) && style.flags & (1 << 14) == 0);
                            if direct && (changes_text || spans != Value::Null || still) {
                                style.flags |= SHAPED_TEXT;
                                node.resource = s.layout.theme.generation();
                            }
                            if direct && style.flags & SHAPED_TEXT != 0 && (style.frame[3] + 2. * loom_render::page_text::OUTSET[1]) * scale > BITMAP_SIDE
                                && s.session.trust() == loom_runtime::model::Trust::App
                                && text_path.is_none() && !props.iter().any(|p| p.key == 244)
                                && tall_text([style.frame[2], style.frame[3]], scale,
                                    loom_runtime::layout::host_text::host_text_ref_from_spans(spans, values).is_some())
                            {
                                style.flags |= TILED_TEXT;
                            }
                            if (counter || roll.is_some())
                                && shown_letters.is_none() && spans == Value::Null
                                && [244, 265, 272].into_iter().all(|key| last(key) == Value::Null)
                                && !s.layout.indents_from_right(cmd.element) && !node.name.contains(['\n', '\r'])
                                && let Some(resources) = labels.as_deref_mut()
                            {
                                let count = || match last(132) {
                                    Value::Int(n) => n.to_string(),
                                    v @ Value::String(_) => name(v).to_owned(),
                                    _ => node.name.clone(),
                                };
                                let look = self.looks.of(&s, cmd.element, cmd.instance);
                                if let Some(run) = self.counters.get(
                                    &s, resources, cmd.instance, &node.name, count, look, scale, roll.map(|r| r.turns),
                                ) && run.fits(style)
                                {
                                    node.name.clear();
                                    tree.labels.push(std::mem::take(&mut node.name));
                                    node.children = run.parts(
                                        style, resources, cmd.instance, node.identity, &mut tree, &mut reserve,
                                        &s, cmd.element, roll.map_or(0., |r| r.progress),
                                    )?;
                                    *style = Style { kind: 5, frame: style.frame, ..Style::default() };
                                    style.args[0] = 1.;
                                    node.resource = 0;
                                } else if counter {
                                    style.args[2] = 1.;
                                    if direct { style.flags |= SHAPED_TEXT; }
                                    node.resource_instance = resources.keep(crate::page::host::counter_text(&s, cmd.instance, &node.name, None)?)?;
                                }
                            }
                        }
                        Op::Fill {
                            frame,
                            color,
                            radius,
                            ellipse,
                        } => {
                            style.kind = 1;
                            let Frame { x, y, .. } = content_frame(frame);
                            style.rect(Frame { x, y, ..frame });
                            style.color = color;
                            style.radii = [if ellipse {
                                0.5 * frame.width.min(frame.height)
                            } else {
                                radius
                            }; 4];
                        }
                        Op::Picture { frame, radius } => {
                            style.radii = [radius; 4];
                            if let Some(slot) = page.media_slot(&layer).ok()? {
                                style.rect(frame);
                                style.kind = 11;
                                node.name = slot.source.into_owned();
                            } else {
                                style.kind = PICTURE;
                                if protected.get() {
                                    node.identity |= PROTECTED_PICTURE;
                                }
                                style.args[1] = s.layout.image_fade_duration(cmd.element);
                                let values = s.session.values();
                                if loom_render::page_paint::checkmark_name(values, props).is_some() {
                                    style.flags |= 128;
                                    if values.double(last(30)).unwrap_or_default() != 0. {
                                        style.flags |= 256;
                                    }
                                    if let Some((plan, _)) = scene.loop_at(i) {
                                        node.looped = Some(Box::new((plan.clone(), LoopPart::Turn)));
                                    }
                                }
                                if let Some((_, opacity)) = fill_opacity.take().filter(|(index, _)| *index == i) {
                                    style.flags |= 64;
                                    style.args[0] = opacity;
                                }
                                style.rect(content_frame(frame));
                                node.name = page.image_name(&layer).ok()?.unwrap_or("").into();
                            }
                        }
                        Op::Vector {
                            frame,
                            picture,
                            color,
                            tint,
                        } => {
                            if !self.direct_controls && s.layout.vector_stroke(cmd.element).moves {
                                failure.set("unsupported moving vector stroke");
                                return None;
                            }
                            let frame = snap_frame(frame);
                            style.rect(frame);
                            let raster = s.session.values().truth(last(113)).unwrap_or(false);
                            let layers = self.vectors.layers(&s, cmd.element, op, frame, self.direct_controls && !raster);
                            if raster && let Some(path) = layers.as_deref().and_then(|paths| vectors::bitmap(paths, frame, scale)) {
                                *style = path.style.clone();
                                style.rect(frame);
                                style.kind = VECTOR_BITMAP;
                                style.flags |= u32::from(s.session.values().truth(last(150)).unwrap_or(false)) << 8;
                                style.args[5] = scale;
                                node.path = path.path.clone();
                            } else if !raster && let Some(layers) = layers {
                                style.kind = 4;
                                node.children = tree.take_children();
                                for mut path in layers.iter().cloned() {
                                    path.identity = node.identity;
                                    path.instance = node.instance;
                                    path.style.rect(frame);
                                    let (place, id) = reserve(node.identity, path.style.kind)?;
                                    node.children.push(id);
                                    tree.add(id, path, place);
                                }
                            } else if self.direct_controls {
                                if frame.width <= 0. || frame.height <= 0. {
                                    return Some(());
                                }
                                let Some(image) = self.vectors.pixels(&s, cmd.element, op, frame, scale, &mut raster_pixels) else {
                                    failure.set("vector unavailable");
                                    return None;
                                };
                                style.kind = 22;
                                style.args = [f64::from(image.width), f64::from(image.height), 0., 0., frame.width, frame.height];
                                node.pixels = Some(image);
                            } else {
                                style.kind = 12;
                                style.args[0] = picture as f64;
                                style.color = tint.unwrap_or(color);
                            }
                        }
                        Op::Corners { .. } | Op::Stroke { .. } => {
                            failure.set("unsupported stroke or corners");
                            return None;
                        }
                    }
                }
                Step::Control { kind: Kind::Scene3D, frame }
                    if let Some(scene) = self.pictures.lists().iter().find(|scene| scene.instance == cmd.instance) =>
                {
                    style.kind = SCENE;
                    style.rect(frame);
                    let [width, height] = scene.draw.size();
                    style.args[..2].copy_from_slice(&[width as f64, height as f64]);
                    node.list = Some(scenes::List(scene.draw.clone()));
                }
                Step::Control { kind: Kind::Scene3D, frame }
                    if let Some(picture) = self.pictures.images().iter().find(|p| p.instance == cmd.instance) =>
                {
                    style.kind = 32;
                    style.rect(frame);
                    style.args[..2].copy_from_slice(&[picture.width as f64,picture.height as f64]);
                    node.rgba = Some(picture.pixels.clone());
                }
                Step::Control { kind: Kind::InfiniteProgress, frame }
                | Step::Path { frame, fill: None, stroke: Some(_), .. }
                    if item.kind == Kind::InfiniteProgress as u8 =>
                {
                    let (arc, ink, timing) = s.layout.progress_ring(scene, cmd.element, frame)?;
                    style.kind = ROTATING_ARC;
                    style.rect(frame);
                    style.color = ink;
                    style.radii = timing;
                    style.args[..5].copy_from_slice(&arc);
                    style.args[5] = scale;
                }
                Step::Control { kind: Kind::GlassWave, frame } if self.direct_controls => {
                    let sample = scene.wave(cmd.instance)?;
                    let frame = snap_frame(frame);
                    style.kind = 4;
                    style.rect(frame);
                    let glass = !sample.disc && labels.as_deref_mut().is_some_and(|h| h.glass_waves());
                    let rim = glass.then_some(if s.layout.theme.dark { 0.135 } else { 0.3 });
                    let (children, count) = wave::layers(sample, frame, node.identity, node.instance, rim, &mut tree, &mut reserve)?;
                    node.children = children;
                    if glass {
                        style.kind = 19;
                        style.args[0] = count as f64;
                    }
                }
                Step::Control { kind: Kind::ChartPreview, frame } if self.direct_controls => {
                    let frame = snap_frame(frame);
                    let Some(image) = steps::chart_preview(&s, cmd, frame, scale, &mut raster_pixels, node.identity, &mut self.charts)? else {
                        return Some(());
                    };
                    style.kind = 22;
                    style.rect(frame);
                    style.args = [f64::from(image.width), f64::from(image.height), 0., 0., frame.width, frame.height];
                    node.pixels = Some(image);
                }
                Step::Control { kind: kind @ (Kind::CodeField | Kind::TimePicker | Kind::TokenField | Kind::SearchField), frame } if labels.is_some() => {
                    let frame = snap_frame(frame);
                    let labels = labels.as_deref_mut()?;
                    node.children = match kind {
                        Kind::CodeField => steps::code_field(scene, &s, cmd, frame, node.identity, labels, scale, &mut tree, &mut reserve)?,
                        Kind::SearchField => steps::search_field(scene, &s, cmd, frame, node.identity, labels, scale, &mut tree, &mut reserve)?,
                        Kind::TokenField => steps::token_field(scene, &s, cmd, frame, node.identity, labels, scale, &mut tree, &mut reserve)?,
                        _ => steps::time_picker(&s, cmd, frame, node.identity, labels, scale, &mut tree, &mut reserve)?,
                    };
                    if !labels.direct || !matches!(kind, Kind::SearchField | Kind::TimePicker) {
                        let mut field = Node { identity: node.identity, instance: cmd.instance, resource: s.resources, ..Node::default() };
                        field.style.control(frame, kind as u8);
                        field.style.args[5] = scale;
                        field.look = self.looks.of(&s, cmd.element, cmd.instance);
                        node.children.extend(tree.add_parts([Some(field)], &mut reserve)?);
                    }
                    style.kind = 5;
                    style.rect(canvas);
                    style.args[0] = 1.;
                }
                Step::Control { kind, frame } => {
                    let error = kind == Kind::Chart && cmd.chart(s.session, s.layout).ok().flatten()
                        .is_some_and(|chart| matches!(chart.error_message(), Ok(Some(_))));
                    let parts = if error || kind == Kind::PieChart || self.direct_controls && matches!(kind, Kind::Chart | Kind::ChartLegend) {
                        let parts = steps::chart(
                            &s, scene, cmd, snap_frame(frame), node.identity, labels.as_deref_mut()?,
                            scale, &mut raster_pixels, &mut self.charts, kind, &mut tree, &mut reserve,
                        )?;
                        Some((parts, 1., None))
                    } else {
                        labels.as_deref_mut().and_then(|labels| match kind {
                            Kind::StepSlider => steps::slider(&s, cmd, frame, node.identity, labels, scale).map(|parts| (parts, 1., None)),
                            Kind::Segments => steps::segments(scene, &s, cmd, snap_frame(frame), node.identity, labels, scale),
                            _ => None,
                        })
                    };
                    if let Some((parts, opacity, clip)) = parts {
                        if let Some(bounds) = clip {
                            style.kind = 4;
                            style.rect(bounds);
                            style.radii = [bounds.height / 2.; 4];
                            style.flags = 64;
                            style.args[5] = opacity;
                        } else {
                            style.kind = 5;
                            style.rect(canvas);
                            style.args[0] = opacity;
                        }
                        node.children = tree.add_parts(parts.into_iter().map(Some), &mut reserve)?;
                    } else {
                        let frame = if kind == Kind::StepSlider {
                            let pad = s.layout.insets(cmd.element);
                            let style_node = s.layout.layout.tree.style(cmd.element);
                            let titled = style_node.has(loom_runtime::layout::style::flag::TITLED);
                            let placed = Frame {
                                x: frame.x + pad.leading,
                                y: if titled { frame.y - pad.bottom } else { frame.y },
                                width: (frame.width - pad.horizontal()).max(0.),
                                height: frame.height,
                            };
                            if !moves
                                && !style_node.has(loom_runtime::layout::style::flag::FRACTIONAL)
                            {
                                snapped(placed, scale)
                            } else {
                                placed
                            }
                        } else {
                            snap_frame(frame)
                        };
                        if kind == loom_runtime::layout::tree::Kind::Media {
                            let layer = loom_render::runtime::DisplayLayer {
                                instance: cmd.instance,
                                element: cmd.element,
                                frame,
                                clip: canvas,
                                opacity: 1.,
                                ops: 0,
                            };
                            node.name = page.media_slot(&layer).ok()??.source.into_owned();
                            style.kind = 11;
                            style.rect(frame);
                            let shape = page.corners(s.layout, &layer).ok()?;
                            style.radii = shape.radii.map(f64::from);
                            style.flags = kind as u32 | u32::from(shape.smooth) << 8 | u32::from(s.layout.paint(cmd.element).clips) << 9;
                        } else if kind != Kind::KeyEntry || !labels.as_ref().is_some_and(|host| host.direct) {
                            style.control(frame, kind as u8);
                        }
                        node.resource = s.resources;
                    }
                }
                Step::Path { frame, fill: None, stroke: Some(stroke), .. }
                    if item.kind == Kind::Spinner as u8 =>
                {
                    if !native_controls.insert(cmd.element) {
                        return Some(());
                    }
                    steps::fins(&mut node, frame, stroke.color, scale, &mut tree);
                }
                Step::Path {
                    path,
                    frame,
                    fits,
                    fill,
                    even_odd,
                    stroke,
                } => {
                    let data = scene.outline(path)?;
                    node.path = mac_path_rows(data)?;
                    let raster = item.kind == Kind::ColorPicker as u8
                        || item.kind == Kind::RadialProgress as u8 && stroke.is_none_or(|line| line.trim.is_none());
                    if raster && frame.width * scale <= 2048. && frame.height * scale <= 2048. {
                        style.kind = VECTOR_BITMAP;
                    } else {
                        style.kind = 20;
                    }
                    style.rect(snap_frame(frame));
                    style.flags =
                        u32::from(fits) | u32::from(even_odd) << 1 | u32::from(fill.is_some()) << 2;
                    style.color = fill.unwrap_or_default();
                    if let Some(line) = stroke {
                        style.flags |= 8 | (line.cap as u32) << 4 | (line.join as u32) << 6;
                        style.radii = line.color;
                        let [start, end] = line.trim.unwrap_or([0., 1.]);
                        style.args = [line.width, start, end, line.phase, 0., 0.];
                        for &dash in line.dash.slice(&scene.dashes)? {
                            node.path.push([5., dash, 0., 0., 0., 0., 0.]);
                        }
                    }
                    if let Some((line, _)) = scene.loop_at(i) {
                        node.looped = Some(Box::new((line.clone(), LoopPart::Line)));
                    }
                    if style.kind == VECTOR_BITMAP {
                        style.args[4] = 10.;
                        style.args[5] = scale;
                    }
                }
                Step::Pattern { shell, pattern, frame } => {
                    let pattern = scene.patterns.get(pattern as usize)?;
                    let shell = snap_shell(shell);
                    style.kind = 42;
                    style.shell(shell);
                    if path_corners {
                        style.flags |= 8;
                    }
                    style.args[0] = pattern.opacity;
                    style.args[1] = f64::from(pattern.blends);
                    style.args[2] = f64::from(cmd.element);
                    style.args[5] = scale;
                    node.resource = s.resources;
                    if let Some(name) = &pattern.name {
                        node.name = name.to_string();
                    }
                    if let Some(size) = pattern.size {
                        let tiles = pattern.tiles(size, frame);
                        if tiles.is_empty() {
                            failure.set("invalid wallpaper size");
                            return None;
                        }
                        if node.operands.capacity() == 0 {
                            node.operands = tree.take_operands();
                        }
                        for tile in tiles {
                            node.operands.extend([tile.x - shell.frame.x, tile.y - shell.frame.y, tile.width, tile.height]);
                        }
                    } else {
                        style.flags |= 128 | u32::from(pattern.tiled) << 8 | u32::from(pattern.from_bottom) << 9;
                        style.args[2..].copy_from_slice(&[frame.x - shell.frame.x, frame.y - shell.frame.y, frame.width, frame.height]);
                    }
                }
            }
            let style = &mut node.style;
            if !scene.shaders.is_empty() && matches!(style.kind, 5..=8 | 26 | 27) && node.looped.is_none()
                && let Some([x, y]) = groups.iter().rev().find_map(|&(_, at, _)| {
                    let parent = &tree.nodes.get(at)?.1.style;
                    (parent.kind == 41).then_some([parent.frame[0], parent.frame[1]])
                })
            {
                if style.kind == 6 {
                    style.args = local_transform(style.args, x - style.frame[0], y - style.frame[1]);
                }
                (style.frame[0], style.frame[1]) = (x, y);
            }
            if matches!(style.kind, 6 | 24) && prop_value(182) == Value::Bool(false) {
                style.flags |= 1 << 8;
            }
            if matches!(style.kind, 5 | 6 | 24) && let Some((track, _)) = node.looped.as_deref()
                && let Some(start) = track.media_start()
            {
                style.radii[2..].copy_from_slice(&[1., start]);
            }
            if matches!(style.kind, 3 | 7) && let Some((track, _)) = scene.loop_at(i)
                && track.has(LoopPart::Shadow)
            {
                style.args[3] = track.commit_delay();
                node.looped = Some(Box::new((track.clone(), LoopPart::Shadow)));
            }
            if style.kind == 11 {
                style.args[0] = s.layout.paint(cmd.element).opacity;
                style.args[2] = fill_opacity.take().filter(|(index, _)| *index == i).map_or(1., |(_, a)| a);
                style.args[3] = if moves { s.layout.moving_opacity(cmd.element).unwrap_or(style.args[0]) } else { style.args[0] };
                style.args[1] = groups.iter().rev().flat_map(|&(_, at, _)| {
                    let style = &tree.nodes[at].1.style;
                    [Some(at), at.checked_sub(1).filter(|_| style.kind == 5 && style.flags == LIST_CONTENT)]
                }).flatten().map(|at| {
                    let group = &tree.nodes[at].1;
                    let parent = &group.style;
                    match parent.kind {
                        5 if group.looped.is_some() => {
                            if let Some(e) = s.layout.element(group.instance as usize)
                                && let Some(level) = s.layout.moving_opacity(e)
                            {
                                self.media_fades.push((e, level));
                                level
                            } else { parent.args[0] }
                        }
                        5 => parent.args[0],
                        4 if parent.flags & (16 | 64) == 64 => parent.args[5],
                        6 if parent.flags & 64 != 0 => parent.color[3],
                        _ => 1.,
                    }
                }).fold(style.args[2], |level, opacity| level * opacity);
            }
            let is_finite = |values: &[f64]| !values.iter().fold(false, |bad, v| bad | !v.is_finite());
            if !(is_finite(&style.frame) && is_finite(&style.args) && is_finite(&style.radii) && is_finite(&style.color) && is_finite(&node.operands)) {
                return None;
            }
            if matches!(style.kind, 9..=13 | 29 | 40 | 41 | DISPLACEMENT) {
                if style.kind != 40 { style.args[5] = scale; }
                if style.kind == 40 && !(style.flags & glass::MATERIAL != 0 && style.args[3] > 0.) && matches!(Kind::from_code(item.kind), Some(Kind::Text | Kind::Image))
                    && let Some(resources) = labels.as_deref_mut()
                {
                    let (instance, look) = resources.panel(&s, cmd.instance, style)?;
                    node.resource_instance = instance;
                    node.look ^= look;
                } else {
                    node.look ^= self.looks.of(&s, cmd.element, cmd.instance);
                }
            }
            let blend = match cmd.step {
                Step::Group { effect: Effect::Transform(_) | Effect::Project { .. }, end: stop } => scene.commands[i + 1..]
                    .iter()
                    .zip(i + 1..)
                    .find(|(next, _)| {
                        !matches!(
                            next.step,
                            Step::Group {
                                effect: Effect::Transform(_) | Effect::Project { .. },
                                ..
                            }
                        )
                    })
                    .and_then(|(next, at)| match next.step {
                        Step::Group {
                            effect: Effect::Mix(mode),
                            end,
                        } if next.instance == cmd.instance
                            && end == stop
                            && absorbed.insert(at) =>
                        {
                            Some(mode)
                        }
                        _ => None,
                    }),
                _ => None,
            };
            let blend = match blend {
                Some(mode) => {
                    let (flags, name) = mixed(
                        mode,
                        item.properties.slice(s.session.properties())?,
                        s.session.values(),
                    )?;
                    Some((
                        Style {
                            kind: 27,
                            flags,
                            ..Style::default()
                        },
                        name,
                    ))
                }
                None => None,
            };
            let mut inside = None;
            let wraps_content = blend.is_some();
            if let Some((outer, name)) = gradient_clip
                .map(|(shell, hard)| {
                    let mut panel = Style { kind: 4, ..Style::default() };
                    panel.shell(shell);
                    panel.flags |= u32::from(hard) << 2;
                    if picker_clip.is_some() {
                        panel.flags |= 256;
                        panel.args[5] = scale;
                    }
                    (panel, String::new())
                })
                .or(blend)
                .or(viewport_fill)
            {
                let (place, id) = reserve(node.identity, style.kind)?;
                let mut children = tree.take_children();
                children.push(id);
                let wrapper = Node {
                    identity: node.identity,
                    instance: node.instance,
                    style: outer,
                    name,
                    children,
                    ..Node::default()
                };
                inside = wraps_content.then_some(tree.nodes.len());
                tree.add(id, node, place);
                node = wrapper;
            }
            let progress = slider_linear && matches!(cmd.step, Step::Fill { .. }) && groups.last()?.0 == i + 1;
            if labels.as_ref().is_some_and(|l| l.direct)
                && matches!(cmd.step, Step::Content(Op::Text { .. }) | Step::Control { kind: Kind::SearchField | Kind::TokenField, .. })
                && let Some(mark) = s.layout.marked_text(cmd.element)
            {
                let origin = frame_on_page(&s.layout.layout.tree, cmd.element);
                let caret = match prop_value(285) {
                    Value::String(id) => s.session.values().string(id).ok(),
                    _ => None,
                };
                let caret = caret.into_iter().chain(["fieldCaret", "indicator"]).filter(|_| mark.from == mark.to);
                let ink = caret.filter_map(|name| s.layout.theme.resolve_color(name)).next();
                let lines = s.layout.marked_rects(cmd.element);
                let selects = item.kind == Kind::Text as u8;
                if selects {
                    let mut style = Style { kind: 20, flags: 4, color: selection_ink(&s.layout.theme, mark.color), ..Style::default() };
                    style.rect(origin);
                    let path = PathRows::Owned(selection_rows(lines));
                    let (place, id) = reserve(node.identity, style.kind)?;
                    tree.add(id, Node { identity: node.identity, instance: cmd.instance, style, path, ..Node::default() }, place);
                    tree.push_child(parent, id)?;
                }
                for rect in lines.iter().filter(|_| !selects) {
                    let mut color = ink.unwrap_or_else(|| s.layout.theme.token("accent"));
                    if mark.from != mark.to && rect.height > 1. { color[3] *= 0.25; }
                    let mut style = Style { kind: 28, color, ..Style::default() };
                    style.rect(snapped(Frame { x: origin.x + rect.x, y: origin.y + rect.y, ..*rect }, scale));
                    let (place, id) = reserve(node.identity, style.kind)?;
                    tree.add(id, Node { identity: node.identity, instance: cmd.instance, style, ..Node::default() }, place);
                    tree.push_child(parent, id)?;
                }
            }
            let kind = if progress { node.style.kind | PROGRESS_FILL } else { node.style.kind };
            let (place, id) = reserve(node.identity, kind)?;
            if kind == 40 && node.resource_instance == 0 {
                prepare_panel(&mut node, place.1.and_then(|at| known.nodes.get(at)).map(|(_, n)| n), labels.as_deref_mut())?;
            }
            if kind == 13 && node.style.flags == Kind::Particles as u32 && item.kind == Kind::Particles as u8
                && let Some(labels) = labels.as_deref_mut()
            {
                let previous = place.1.and_then(|at| known.nodes.get(at)).map(|(_, n)| n)
                    .filter(|n| n.style.kind == kind && n.style.flags == node.style.flags)
                    .filter(|_| self.stamp.is_some_and(|stamp| stamp.0 == s.session_id && stamp.2 == s.resources && stamp.3 == scale.to_bits()));
                if let Some(old) = previous.filter(|n| n.look == node.look && n.style.frame[2..] == node.style.frame[2..]) {
                    node.resource = old.resource;
                    node.style.args[0] = old.style.args[0];
                } else {
                    let [_, _, width, height] = node.style.frame;
                    let kept = previous.map(|n| (n.resource, n.style.args[0] != 0.));
                    let (bytes, cells, playing) = crate::page::host::emitter(&s, cmd.element, prop_value(82), [width, height], kept)?;
                    node.resource_instance = labels.keep(bytes)?;
                    node.resource = cells;
                    node.style.args[0] = f64::from(playing);
                }
            }
            if node.style.kind == 42 && node.style.args[1] != 0. {
                let last = tree.nodes.get(parent)?.1.children.last().copied();
                let paper = last.filter(|&id| tree.nodes.iter().rev().any(|(other, n)| *other == id && n.identity == node.identity));
                if let Some(paper) = paper {
                    let owner = &mut tree.nodes.get_mut(parent)?.1;
                    owner.children.pop();
                    if stencil_starts.get(&parent).is_some_and(|&start| i < start) {
                        owner.style.args[0] -= 1.;
                    }
                    if node.children.capacity() == 0 {
                        node.children = tree.take_children();
                    }
                    node.children.push(paper);
                }
            }
            let owner = &mut tree.nodes.get_mut(parent)?.1;
            if owner.style.kind == 4 && owner.style.flags & RESIZE_FROM_BOTTOM != 0 {
                if node.style.kind != 6 || node.style.flags & RESIZE_FROM_BOTTOM == 0 {
                    owner.style.flags &= !BOTTOM_CONTENT;
                } else if owner.children.is_empty() {
                    owner.style.flags |= BOTTOM_CONTENT;
                }
            }
            if owner.children.capacity() == 0
                && let Some(buf) = tree.child_lists.pop()
            {
                owner.children = buf;
            }
            if node.style.kind == 10 && owner.style.kind == 6
                && owner.children.is_empty() && groups.last().is_some_and(|&(end, at, _)| end == i + 1 && at == parent)
                && owner.looped.is_none() && owner.style.flags == 0 && owner.style.args[..4] == [1., 0., 0., 1.]
            {
                owner.style.frame = node.style.frame;
            }
            if owner.style.kind == DISPLACEMENT {
                let frame = if owner.children.is_empty() { node.style.frame } else { owner.style.frame };
                owner.style.args[..4].copy_from_slice(&frame);
            }
            if stencil_starts.get(&parent).is_some_and(|&start| i < start) {
                owner.style.args[0] += 1.;
            }
            let mut ancestor = if track_underlays { item.parent } else { None };
            while let Some(container) = ancestor {
                let std::collections::hash_map::Entry::Vacant(start) = first_child.entry((parent, container)) else {
                    break;
                };
                start.insert((owner.children.len(), node.identity));
                ancestor = s.session.instances().get(container as usize)?.parent;
            }
            if track_underlays && matches!(cmd.step, Step::Fill { .. })
                && let Some((index, child)) = first_child.get_mut(&(parent, cmd.instance))
                && (initial || self.previous.underlays.contains(&(node.identity, *child)))
                && item.properties.slice(s.session.properties())?.iter().any(|p| {
                    p.key == BORDER_SIDES && p.action.is_none() && p.value != Value::Null
                })
            {
                tree.underlays.insert((node.identity, *child));
                owner.children.insert(*index, id);
                *index += 1;
            } else {
                owner.children.push(id);
            }
            if item.kind == Kind::TextField as u8
                && matches!(node.style.kind, 1 | 2 | 4 | 28 | 31)
                && matches!(cmd.step, Step::Fill { .. } | Step::Border { .. })
            {
                node.style.flags |= 128;
            }
            if let Some((kind, shell, color, flags)) = shape_fill {
                let (fill_place, fill_id) = reserve(node.identity, kind)?;
                if node.children.capacity() == 0 {
                    node.children = tree.take_children();
                }
                node.children.push(fill_id);
                let mut fill = Node { identity: node.identity, instance: node.instance, ..Node::default() };
                fill.style.kind = kind;
                fill.style.shell(shell);
                fill.style.flags |= flags;
                fill.style.color = color;
                tree.add(fill_id, fill, fill_place);
            }
            if let Some(end) = end {
                if let Some(thumb) = slide::thumb(&s, cmd, || tree.take_operands()) {
                    let (site, id) = reserve(node.identity, SCROLL_THUMB)?;
                    tree.push_child(parent, id)?;
                    tree.add(id, thumb, site);
                }
                if node.style.kind == 4 && item.kind == Kind::Scroll as u8 && s.layout.groups_scrolled_rows(cmd.element) {
                    let (site, content) = reserve(node.identity, LIST_CONTENT)?;
                    let mut style = Style { kind: 5, flags: LIST_CONTENT, ..Style::default() };
                    style.args[0] = 1.;
                    let layer = Node { identity: node.identity, instance: node.instance, style, ..Node::default() };
                    if node.children.capacity() == 0 {
                        node.children = tree.take_children();
                    }
                    node.children.push(content);
                    tree.add(id, node, place);
                    groups.push((end, tree.nodes.len(), plane));
                    tree.add(content, layer, site);
                    return Some(());
                }
                groups.push((end, inside.unwrap_or(tree.nodes.len()), plane));
            }
            if let Some((canvas, args)) = thumb_lens {
                let (site, lens) = reserve(node.identity, THUMB_LENS)?;
                let mut style = Style::default();
                style.thumb_lens(canvas, args);
                let raised = Node { identity: node.identity, instance: node.instance, style, ..Node::default() };
                tree.nodes.get_mut(parent)?.1.children.push(lens);
                tree.add(id, node, place);
                tree.add(lens, raised, site);
                return Some(());
            }
            let found = if matches!(cmd.step, Step::Content(Op::Text { .. })) { s.layout.found_marks(cmd.element) } else { &[] };
            let ([x, y, ..], identity, instance) = (node.style.frame, node.identity, node.instance);
            tree.add(id, node, place);
            for &(mark, color) in found {
                let mut style = Style { kind: 28, color, ..Style::default() };
                style.rect(snapped(Frame { x: x + mark.x, y: y + mark.y, ..mark }, scale));
                let (place, id) = reserve(identity, style.kind)?;
                tree.add(id, Node { identity, instance, style, ..Node::default() }, place);
                tree.push_child(parent, id)?;
            }
            Some(())
        };
        let mut omitted_until = 0;
        for (i, cmd) in scene.commands.iter().enumerate() {
            if draw(i, cmd, i < omitted_until).is_none() {
                command.get_or_insert((i, cmd.element, cmd.instance));
                let scope = if let Step::Group { end, .. } = cmd.step {
                    omitted_until = omitted_until.max(end as usize);
                    Scope::Group
                } else { Scope::Item };
                let identity = s.session.instances().get(cmd.instance as usize).map_or(0, |n| n.identity.0);
                self.failures.note(identity, scope, failure.replace("invalid display operands"), report_recovery);
            }
        }
        let last = scene.commands.len();
        if leaving.waits(last) {
            let _ = leaving.open(last, false, &mut tree, &mut planes, &groups, canvas, &mut reserve, &stencil_starts);
            let _ = leaving.open(last, true, &mut tree, &mut planes, &groups[..1], canvas, &mut reserve, &stencil_starts);
        }
        for &(_, at, _) in groups.iter().skip(1) {
            close_group(at, &mut tree, labels.as_deref_mut())?;
        }
        marks.resize(marked + 1, tree.nodes.len() as u32);
        tree.remember(scene, &marks);
        recycle_vec(&mut marks, 4096);
        self.marks = marks;
        leaving.fill(scene, known, &slid, &mut tree, |view| labels.as_ref().is_some_and(|labels| labels.hands_exit(view)));
        let shield = (capture_end > 0).then_some(canvas);
        let _ = effects::mount(s.effects, s.seconds, s.resources, shield, &mut tree, &mut reserve, &protected);
        recycle(&mut first_child);
        self.first_child = first_child;
        recycle(&mut all);
        self.by_place = all;
        recycle_vec(&mut groups, 512);
        self.groups = groups;
        Some(tree)
    }
}

fn glass_host(identity: u64, instance: u32, resource: u64, frame: Frame, spacing: f64) -> Node {
    let mut host = Node { identity, instance, resource, ..Node::default() };
    host.style.kind = GLASS_GROUP;
    host.style.rect(frame);
    host.style.args[0] = spacing;
    host.style.args[1] = frame.width;
    host
}

fn picker_paint(scene: &Scene, at: usize) -> Option<(Step, Option<Shell>)> {
    let index = if matches!(scene.commands[at].step, Step::Border { .. }) { at.checked_sub(1)? } else { at };
    let paint = &scene.commands[index];
    let edge = scene.commands.get(index + 1)?;
    let Step::Border { shell, stroke } = edge.step else { return None };
    if edge.instance != paint.instance || edge.element != paint.element {
        return None;
    }
    let (Step::Fill { shell: area, .. } | Step::Shade { shell: area, .. }) = paint.step else { return None };
    if area != shell {
        return None;
    }
    if at == index {
        return Some((Step::Fill { shell, color: stroke.color }, None));
    }
    let inset = stroke.width;
    let mut inner = shell;
    inner.frame.x += inset;
    inner.frame.y += inset;
    inner.frame.width = (shell.frame.width - 2. * inset).max(0.);
    inner.frame.height = (shell.frame.height - 2. * inset).max(0.);
    inner.radii = shell.radii.map(|r| (r - inset).max(0.));
    match paint.step {
        Step::Fill { color, .. } => Some((Step::Fill { shell: inner, color }, None)),
        Step::Shade { gradient, .. } => Some((Step::Shade { shell: Shell { radii: [0.; 4], ..shell }, gradient }, Some(inner))),
        _ => None,
    }
}

#[cfg(test)]
fn named(page: u64, node: u32, ordinal: u32) -> Option<u64> {
    with_page_snapshot(page, |s| {
        let list = s.session.instances();
        let mut same = (0..list.len()).filter(|&at| list[at].node.0 == node);
        same.find(|&at| name(list, at) == ordinal).map(|at| list[at].identity.0)
    })?
}

#[cfg(test)]
pub(crate) fn anchor(handle: u64, page: u64, node: u32, ordinal: u32) -> Option<u64> {
    if node == u32::MAX {
        return last_layer(handle, page, ordinal);
    }
    let identity = named(page, node, ordinal)?;
    let state = find::<Mutex<Presenter>>(handle)?;
    let state = state.try_lock().ok()?;
    let mut nodes = state.previous.nodes.iter();
    nodes.find(|(_, node)| node.style.kind == 9 && node.identity == identity).map(|(id, _)| *id)
}

pub(crate) fn frame_on_page(tree: &loom_runtime::layout::tree::Tree, element: u32) -> Frame {
    let mut frame = tree.n(element).frame;
    let mut at = tree.n(element).parent;
    while at != loom_runtime::layout::tree::NIL {
        let (outer, offset) = (tree.n(at).frame, tree.offset(at));
        frame.x += outer.x - offset.x;
        frame.y += outer.y - offset.y;
        at = tree.n(at).parent;
    }
    frame
}

#[cfg(test)]
fn last_layer(handle: u64, page: u64, scroll: u32) -> Option<u64> {
    let state = find::<Mutex<Presenter>>(handle)?;
    let state = state.try_lock().ok()?;
    let nodes = &state.previous.nodes;
    with_page_snapshot(page, |s| {
        let scroll = s.layout.element(scroll as usize)?;
        let holds = |id: u64, node: &Node| {
            let own = (!is_root(id)).then(|| s.layout.element(node.instance as usize)).flatten();
            own.is_some_and(|e| s.layout.is_inside(e, scroll))
        };
        let at = nodes.iter().rposition(|(id, node)| holds(*id, node))?;
        let mut last = nodes[at].0;
        for (id, node) in nodes[..at].iter().rev() {
            if node.children.contains(&last) {
                if !holds(*id, node) {
                    let is_own = !is_root(*id) && s.layout.element(node.instance as usize) == Some(scroll);
                    let shown = |child: &&u64| is_own || nodes.iter().rev().any(|(id, node)| id == *child && holds(*id, node));
                    last = *node.children.iter().rev().find(shown)?;
                    break;
                }
                last = *id;
            }
        }
        Some(last)
    })?
}

impl Presenter {
    fn set_routes(&mut self, s: &Snapshot<'_, '_>, routes: &[u64]) {
        if self.routes == routes { return }
        self.flight_origins.retain(|(id, _)| routes.contains(id));
        for &id in routes {
            if !self.routes.contains(&id)
                && let Some(at) = s.layout.mounted_instance(loom_runtime::identity::InstanceId(id))
                && let Some(y) = crate::page::flights::origin(s, at as usize)
            {
                self.flight_origins.push((id, y));
            }
        }
        self.routes.clear();
        self.routes.extend_from_slice(routes);
        self.stamp = None;
    }
}

#[cfg(test)]
pub(crate) fn route(handle: u64, page: u64, index: usize, element: Option<(u32, u32)>) -> Option<()> {
    if index >= MOST_ROUTES { return None }
    let target = element.map(|(node, ordinal)| named(page, node, ordinal).unwrap_or(u64::MAX));
    let state = find::<Mutex<Presenter>>(handle)?;
    let mut state = state.try_lock().ok()?;
    with_page_snapshot(page, |s| state.set_routes(&s, target.as_slice()))
}

#[cfg(test)]
fn hold(handle: u64, identity: u64, holds: bool) -> Option<u64> {
    let state = find::<Mutex<Presenter>>(handle)?;
    let mut state = state.try_lock().ok()?;
    if state.held.contains(&identity) != holds {
        state.held.retain(|&id| id != identity);
        state.held.extend(holds.then_some(identity));
        state.stamp = None;
    }
    let mut nodes = state.previous.nodes.iter();
    nodes.find(|(_, node)| node.style.kind == HELD && node.identity == identity).map(|(id, _)| *id)
}

#[cfg(test)]
pub(crate) fn present(handle: u64, page: u64, scale: f64, ctx: usize, sink: Sink) -> Option<u32> {
    present_raised(handle, page, scale, false, ctx, sink, None)
}

pub(crate) fn present_raised(handle: u64, page: u64, scale: f64, raises: bool, ctx: usize, sink: Sink, routes: Option<&[u64]>) -> Option<u32> {
    if !scale.is_finite() || scale <= 0. {
        return None;
    }
    let state = find::<Mutex<Presenter>>(handle)?;
    let mut state = state.try_lock().ok()?;
    if state.raises_in_scrolls != raises {
        state.raises_in_scrolls = raises;
        state.stamp = None;
    }
    state.reason.clear();
    let mut command = None;
    let mut next_frame = 0;
    let mut scrolled = None;
    let mut leased = false;
    let tick = crate::page::host::DISPLAY_TICK.get();
    const PENDING_IMAGE: u32 = 1 << 31;
    let snapshot = crate::page::with_display(page, |s, labels| {
        if let Some(routes) = routes { state.set_routes(&s, routes) }
        next_frame = u32::from(labels.next_frame) << 2;
        let stamp = (s.session_id, s.revision, s.resources, scale.to_bits(), (labels.reduces_motion, labels.hosts_glass));
        if Some(stamp) == state.stamp
            && (tick || !state.pending_images)
            && !state.files.is_refused
            && state.media_fades.iter().all(|&(e, level)| s.layout.moving_opacity(e) == Some(level))
        {
            return Some((stamp, None));
        }
        let state = &mut *state;
        let only_revision = state.stamp.is_some_and(|old| (old.0, old.2, old.3, old.4) == (stamp.0, stamp.2, stamp.3, stamp.4));
        if only_revision && (tick || !state.pending_images) && !state.files.is_refused
            && state.media_fades.iter().all(|&(e, level)| s.layout.moving_opacity(e) == Some(level))
        {
            scrolled = state.scrolled(&s, scale);
            if scrolled.is_some() { return Some((stamp, None)); }
        }
        let drawn = slide::Drawn::of(&s);
        if state.stamp.is_none_or(|stamp| stamp.0 != s.session_id) { state.panels = Default::default(); }
        let kept = state.files.prepare(std::time::Instant::now(), &s, &mut state.pictures, true,
            || send(sink, ctx, 20, 0, &Node::default()),
            |name, model, file| {
                let ticket = crate::scene_files::Ticket::new(page, file);
                let node = Node { name: name.to_owned(), ..Node::default() };
                send(sink, ctx, if model { 21 } else { 22 }, ticket.id(), &node).then_some(ticket)
            },
        );
        if let Some(kept) = kept { send(sink, ctx, 35, kept.as_millis() as u64, &Node::default()); }
        state.panels.begin(s.resources);
        labels.clear();
        labels.native_rolls = Some(Vec::new());
        state.pictures.glyph_mask = state.files.enabled.then_some(scene_letters::mask);
        state.pictures.pipelines = Some(scenes::pipelines(sink, ctx));
        let session = s.session;
        leased = !session.leased_lists().is_empty();
        let frame = state.collect_frame(s, scale, &mut command, Some(labels));
        if next_frame == 0 && labels.direct && (!state.pictures.lists().is_empty() || !state.pictures.images().is_empty()) && session.scene_moving() {
            next_frame = 4;
        }
        state.pictures.pipelines = None;
        if frame.is_none() { labels.native_rolls = None; }
        if labels.native_rolls.as_ref().is_some_and(Vec::is_empty) { state.counters.retire_rolls(); }
        let frame = frame?;
        state.drawn = drawn;
        state.charts.end();
        Some((stamp, Some(frame)))
    });
    let Some(Some((stamp, next))) = snapshot else {
        let name = if !state.reason.is_empty() {
            std::mem::take(&mut state.reason)
        } else if let Some((index, element, instance)) = command {
            format!("Invalid display operands in command {index} at element {element}, instance {instance}")
        } else if snapshot.is_none() {
            "Rust page snapshot unavailable".into()
        } else {
            "Display surface unavailable".into()
        };
        send(sink, ctx, 7, 0, &Node { name, ..Node::default() });
        return None;
    };
    if let Some(scrolled) = scrolled {
        state.show(scrolled, ctx, sink);
        state.stamp = Some(stamp);
        crate::page_presented(page, stamp.1);
        return Some(1 | next_frame | (u32::from(state.pending_images) << 3));
    }
    let Some(mut next) = next else { return Some(u32::from(state.settle(ctx, sink)) | next_frame | (u32::from(state.pending_images) << 3)) };
    let mut pending_images = false;
    state.panels.submit(ctx, sink);
    {
        let state = &mut *state;
        state.scenes.prepare(sink, ctx, &state.pictures);
    }
    let slid = state.slide.take();
    let slid = |id| slid.as_ref().is_some_and(|plan| plan.moved(id));
    let state = &mut *state;
    places::follow(&state.previous, &mut next, &mut state.by_id);
    recycle(&mut state.by_id);
    let old = &state.previous.nodes;
    state.gone.clear();
    state.gone.resize(old.len(), true);
    let renewed = state.stamp.is_some_and(|old| old.0 != stamp.0);
    state.changes.clear();
    state.moves.clear();
    state.orders.clear();
    state.slides.clear();
    for (idx, ((id, n), place)) in next.nodes.iter_mut().zip(&next.places).enumerate() {
        let before = place.1.map(|at| {
            state.gone[at] = false;
            &old[at].1
        });
        if tick && matches!(n.style.kind, 10 | 11 | 18) && before.is_some_and(|o| o.style.kind == n.style.kind && o.style.flags & PENDING_IMAGE != 0) {
            n.style.flags |= PENDING_IMAGE;
            pending_images = true;
        }
        if n.style.kind == PICTURE && n.style.flags & 128 == 0 {
            let [_, _, width, height] = n.style.frame;
            n.style.args[2..4].copy_from_slice(&[width, height]);
            if let Some(prior) = before.filter(|p| p.style.kind == PICTURE && p.name == n.name
                && p.resource == n.resource && p.look == n.look && p.style.args[5] == n.style.args[5] && !renewed)
            {
                let [_, _, w, h, ..] = prior.style.args;
                if width <= w && height <= h && width * h == height * w {
                    n.style.args[2..4].copy_from_slice(&[w, h]);
                }
            }
        }
        if n.style.kind == 9 && n.style.flags & ANIMATED_TEXT == 0 && let Some(prior) = before.filter(|o| o.style.kind == 9) {
            if n.style.flags & STREAM_TEXT != 0 && n.name != prior.name && n.style.radii[3] > 0. {
                use loom_motion::text_stream::{is_numeric_update, shared_prefix};
                if !is_numeric_update(&prior.name, &n.name) {
                    let prefix = shared_prefix(&prior.name, &n.name);
                    n.style.radii[1] = (1 + n.name[..prefix].encode_utf16().count()) as f64;
                    n.style.radii[3] = 0.;
                }
            }
            n.edits = (prior.edits + u8::from(n.name != prior.name)).min(2);
            if n.edits == 2 {
                n.style.flags |= CHANGING_TEXT;
            }
        }
        if is_root(*id) {
            if slid(*id) || before.map_or([0.; 2], |o| o.style.inner) != n.style.inner {
                state.slides.push(idx);
            }
        } else {
            if let Some(o) = before {
                scenes::wait(sink, ctx, *id, o, n);
                if n.is_leaving && n.identity != 0 && !send_style(sink, ctx, 36, *id, &n.style) {
                    *n = Node { style: Style { kind: 5, frame: n.style.frame, ..Style::default() }, instance: n.instance, is_leaving: true, ..Node::default() };
                }
            }
            match before {
                Some(o) if o.pixels == n.pixels
                    && o.path == n.path
                    && o.looped == n.looped
                    && o.rgba == n.rgba
                    && o.list == n.list
                    && o.shade == n.shade
                    && o.stops == n.stops
                    && o.operands == n.operands
                    && o.name == n.name
                    && o.resource == n.resource
                    && (o.instance == n.instance || n.is_leaving || n.keeps_its_look())
                    && o.look == n.look
                    && (n.style.kind != GLASS_GROUP || o.children == n.children)
                    && (!renewed || n.is_plain()) => match o.style.change(&n.style) {
                    Change::Same if slid(*id) => state.moves.push(idx),
                    Change::Same => {}
                    Change::Place => state.moves.push(idx),
                    Change::Look => state.changes.push(idx),
                },
                _ => state.changes.push(idx),
            }
        }
        if before.map_or(&[][..], |o| o.children.as_slice()) != n.children
            || n.style.kind == 19 && before.is_none_or(|o| o.style.args[0] != n.style.args[0])
        {
            state.orders.push(idx);
        }
    }
    let any_gone = state.gone.iter().any(|&removed| removed);
    let changed = !(state.slides.is_empty() && state.changes.is_empty() && state.moves.is_empty() && state.orders.is_empty() && !any_gone);
    let empty = Node::default();
    if changed {
        let mut replaced = Set::default();
        for &idx in &state.changes {
            let (id, n) = &mut next.nodes[idx];
            if tick && matches!(n.style.kind, 10 | 11 | 18) {
                n.style.flags |= PENDING_IMAGE;
                pending_images = true;
            }
            let flags = n.style.flags;
            if matches!(n.style.kind, 40 | GLASS_GROUP) {
                n.style.flags |= state.glass.prepare(next.places[idx].1.map(|at| &old[at].1), n);
            }
            if n.style.kind == PICTURE && flags & 128 == 0 && !renewed
                && let Some(at) = next.places[idx].1
            {
                let prior = &old[at].1;
                if prior.style.kind == PICTURE && prior.identity == n.identity && prior.resource == n.resource
                    && prior.style.flags & (128 | PENDING_IMAGE) == 0
                {
                    if prior.name == n.name {
                        n.style.flags |= SHOW_PREVIOUS;
                        if prior.look == n.look && prior.style.args[2..4] == n.style.args[2..4] && prior.style.args[5] == n.style.args[5] {
                            n.style.flags |= KEEP_REQUEST;
                        }
                    } else if n.identity & PROTECTED_PICTURE == 0 && prior.style.frame[2..] == n.style.frame[2..] {
                        n.style.flags |= SHOW_PREVIOUS;
                    }
                }
            }
            let prepared = send(sink, ctx, 0, *id, n);
            n.style.flags = flags;
            if !prepared {
                let scope = if n.children.is_empty() { Scope::Item } else { Scope::Group };
                state.failures.note(n.identity, scope, "layer unavailable", report_recovery);
                *n = Node {
                    style: Style { kind: 5, frame: n.style.frame, ..Style::default() },
                    identity: n.identity,
                    instance: n.instance,
                    children: std::mem::take(&mut n.children),
                    ..Node::default()
                };
            }
            if let Some(at) = next.places[idx].1 && old[at].1.style.kind != n.style.kind {
                state.gone[at] = true;
                replaced.insert(*id);
            }
        }
        if !replaced.is_empty() {
            for (idx, (id, node)) in next.nodes.iter().enumerate() {
                if replaced.contains(id) || node.children.iter().any(|id| replaced.contains(id)) {
                    state.orders.push(idx);
                }
            }
            state.orders.sort_unstable();
            state.orders.dedup();
        }
        send(sink, ctx, 1, 0, &empty);
        if !renewed {
            for &idx in &state.changes {
                let (id, n) = &next.nodes[idx];
                if n.style.kind == 5 && n.style.radii[3] > 0.
                    && let Some(before) = next.places[idx].1
                    && old[before].1.style.args[1] != n.style.args[1]
                {
                    send_style(sink, ctx, 12, *id, &n.style);
                }
            }
        }
        let defer_removal = leased && any_gone && replaced.is_empty();
        let mut remove = || {
            let protected = Style { kind: CAPTURE, ..Style::default() };
            for (at, ((id, _), &removed)) in old.iter().zip(&state.gone).enumerate() {
                if removed {
                    let style = if state.previous.protected(at) { &protected } else { &empty.style };
                    let prior = &old[at].1.style;
                    if matches!(prior.kind, 40 | GLASS_GROUP | DISPLACEMENT) {
                        let flags = state.glass.retire(prior);
                        let retiring = Style { kind: style.kind, flags, ..Style::default() };
                        send_style(sink, ctx, 4, *id, &retiring);
                    } else {
                        send_style(sink, ctx, 4, *id, style);
                    }
                }
            }
        };
        if !defer_removal && (any_gone || !replaced.is_empty()) { remove(); }
        for &idx in &state.changes {
            let (id, n) = &mut next.nodes[idx];
            if n.style.kind == 9 && !renewed
                && let Some(before) = next.places[idx].1
            {
                let prior = &old[before].1;
                if let Some(roll) = counters::transition(prior, n) {
                    send_style(sink, ctx, 11, *id, &roll);
                } else if n.style.flags & (1 << 14) == 0 && n.style.radii[3] > 0. && n.name != prior.name {
                    send_style(sink, ctx, 12, *id, &n.style);
                }
            }
            if n.style.kind == 40 && n.operands.len() == 4 {
                n.style.color.swap_with_slice(&mut n.operands);
                send_style(sink, ctx, 2, *id, &n.style);
                n.style.color.swap_with_slice(&mut n.operands);
            } else if n.pixels.is_some() && next.places[idx].1.is_some_and(|at| old[at].1.pixels == n.pixels) {
                send_style(sink, ctx, 2, *id, &n.style);
            } else if n.list.is_some() {
                let is_shown = send(sink, ctx, 2, *id, n);
                state.scenes.sent(&mut next.nodes[idx].1, is_shown, &mut state.pictures);
            } else {
                send(sink, ctx, 2, *id, n);
            }
        }
        if defer_removal { remove(); }
        for &idx in &state.slides {
            let (id, n) = &next.nodes[idx];
            send(sink, ctx, 9, *id, n);
        }
        for &idx in &state.moves {
            let (id, n) = &next.nodes[idx];
            send(sink, ctx, 8, *id, n);
        }
        for &idx in &state.orders {
            let (id, n) = &next.nodes[idx];
            send(sink, ctx, 3, *id, n);
        }
        send(sink, ctx, 5, 0, &empty);
    }
    recycle_vec(&mut state.gone, 4096);
    recycle_vec(&mut state.changes, 4096);
    recycle_vec(&mut state.moves, 4096);
    recycle_vec(&mut state.orders, 4096);
    recycle_vec(&mut state.slides, 4096);
    state.spare = std::mem::replace(&mut state.previous, next).emptied();
    state.failures.finish();
    state.stamp = Some(stamp);
    state.pending_images = pending_images;
    crate::page_presented(page, stamp.1);
    Some(u32::from(changed) | next_frame | (u32::from(pending_images) << 3))
}

#[cfg(test)]
#[derive(Clone)]
pub(crate) struct Shown {
    pub(crate) kind: u32,
    pub(crate) flags: u32,
    pub(crate) frame: [f64; 4],
    pub(crate) color: [f64; 4],
    pub(crate) radii: [f64; 4],
    pub(crate) args: [f64; 6],
    pub(crate) shift: [f64; 2],
    pub(crate) inner: [f64; 2],
    pub(crate) text: String,
    pub(crate) label: Vec<u8>,
    pub(crate) rows: Vec<[f64; 7]>,
    pub(crate) parts: Vec<Shown>,
}

#[cfg(test)]
fn field_parts(tree: &Tree, labels: &crate::page::ControlResources<'_>, instance: u32) -> Vec<Shown> {
    fn part(tree: &Tree, labels: &crate::page::ControlResources<'_>, id: u64) -> Shown {
        let node = &tree.nodes.iter().find(|(at, _)| *at == id).unwrap().1;
        Shown {
            kind: node.style.kind,
            flags: node.style.flags,
            frame: node.style.frame,
            color: node.style.color,
            radii: node.style.radii,
            args: node.style.args,
            shift: node.style.shift,
            inner: node.style.inner,
            text: node.name.clone(),
            rows: node.looped.as_ref().map_or_else(Vec::new, |looped| node.loop_rows(&looped.0, looped.1)),
            label: labels.label(node.resource_instance).unwrap_or_default().to_vec(),
            parts: node.children.iter().map(|&id| part(tree, labels, id)).collect(),
        }
    }
    let field = tree.nodes.iter().find(|(_, node)| node.instance == instance && node.style.kind == 5).unwrap();
    part(tree, labels, field.0).parts
}

#[cfg(test)]
pub(crate) fn shown(page: u64, scale: f64, instance: u32) -> Vec<Shown> {
    crate::page::with_display(page, |s, labels| {
        let tree = Presenter::default().collect_frame(s, scale, &mut None, Some(&mut *labels)).unwrap();
        field_parts(&tree, labels, instance)
    }).unwrap()
}

#[cfg(test)]
pub(crate) fn kept(page: u64, scale: f64, instance: u32) -> impl Fn() -> Vec<Shown> {
    extern "C" fn accept(_: usize, _: u32, _: u64, _: u64, _: u32, _: &Style, _: *const u8, _: usize, _: *const u64, _: usize) -> bool { true }
    let handle = open();
    move || {
        present(handle.id, page, scale, 0, accept).unwrap();
        let state = find::<Mutex<Presenter>>(handle.id).unwrap();
        let state = state.lock().unwrap();
        crate::page::with_display(page, |_, labels| field_parts(&state.previous, labels, instance)).unwrap()
    }
}

#[test]
fn mac_path_clears_malformed_geometry_but_keeps_the_byte_limit() {
    let limit = loom_vectors::path::MAX_BYTES;
    assert_eq!(mac_path("M0 0 H V H0 Z".into()), Some(Vec::new()));
    assert_eq!(mac_path("".into()), Some(Vec::new()));
    let mut path = String::from("M0 0 L2 3");
    path.push_str(&" ".repeat(limit - path.len()));
    assert_eq!(mac_path(path.as_str().into()).map(|rows| rows.len()), Some(2));
    path.push(' ');
    assert_eq!(mac_path(path.as_str().into()), None);
}

#[test]
fn mac_moving_mask_starts_before_and_ends_after_its_host() {
    let host = Frame { x: 10., y: 4., width: 100., height: 20. };
    let mut style = Style::default();
    for (band, travel) in [(40., 140.), (0., 101.)] {
        let operand = MaskOperand::Sweep { thinking: false, band: Some(band), alpha: 0.3, period: 1. };
        assert_eq!(style.moving_mask(host, &operand), Some(()));
        assert_eq!(style.args[4], travel);
        if band == 40. {
            assert_eq!(style.args, [-10., 14., 380., 20., 140., 0.]);
            for (stop, expected) in style.radii[..3].iter().zip([170., 190., 210.]) {
                assert!((stop * 380. - expected).abs() <= 1e-9);
            }
            let left = style.args[0] - style.args[2] / 2.;
            assert!(left + travel <= host.x);
            assert!(left + style.args[2] >= host.x + host.width);
        }
    }
}

#[test]
fn mac_moving_mask_geometry_and_limits() {
    let bounds = Frame { x: 7., y: 13., width: 120., height: 30. };
    let mut style = Style::default();
    let pending = MaskOperand::Sweep {
        thinking: false, band: None, alpha: 0.3, period: 1.,
    };
    assert_eq!(style.moving_mask(bounds, &pending), Some(()));
    assert_eq!(style.args, [-33., 28., 520., 30., 200., 0.]);
    assert_eq!(style.radii, [0.5 - 40. / 520., 0.5, 0.5 + 40. / 520., 1.]);
    let thinking = MaskOperand::Sweep {
        thinking: true, band: None, alpha: 2., period: -1.,
    };
    assert_eq!(style.moving_mask(bounds, &thinking), Some(()));
    assert_eq!(style.args, [-53., 28., 600., 30., 240., 0.]);
    assert_eq!(style.color[1], 1.);
    assert_eq!(style.radii[3], 0.05);
    let narrow = MaskOperand::Sweep {
        thinking: true, band: Some(0.5), alpha: -1., period: 61.,
    };
    assert_eq!(style.moving_mask(bounds, &narrow), Some(()));
    assert_eq!(style.args, [6.5, 28., 362., 30., 121., 0.]);
    assert_eq!(style.color[1], 0.);
    assert_eq!(style.radii[3], 60.);
    assert_eq!(style.moving_mask(bounds, &MaskOperand::Shimmer), Some(()));
    assert_eq!(style.radii, [0., 0.15, 0.3, 1.6]);
    assert_eq!(style.args, [-0.6, -0.3, 0., 1., 1.3, 1.6]);
}

#[test]
fn wallpaper_axis_preserves_the_ramp_beyond_the_clip() {
    let mut stops = [[-0.375, 1., 0., 0., 1.], [1.375, 0., 1., 0., 1.]];
    assert_eq!(
        wallpaper_axis([400., 700.], [1., 0.], &mut stops),
        Some(([-0.375, 0.5], [1.375, 0.5]))
    );
    assert_eq!(stops, [[0., 1., 0., 0., 1.], [1., 0., 1., 0., 1.]]);
    assert_eq!(
        wallpaper_axis([400., 200.], [0.5, -1.], &mut stops),
        Some(([0., 1.], [1., 0.]))
    );
    assert_eq!(wallpaper_axis([0.; 2], [1., 0.], &mut stops), None);
    assert_eq!(wallpaper_axis([10.; 2], [1., 0.], &mut []), None);
}

#[test]
fn scrolling_a_whole_pixel_picture_across_zero_keeps_its_size() {
    for scale in [1., 2.] {
        for step in 1..=60 {
            let offset = f64::from(step) / (scale * 2.);
            let frame = Frame { x: -offset, y: -offset, width: 60., height: 21. };
            let placed = snapped(frame, scale);
            assert_eq!([placed.width, placed.height], [60., 21.]);
            let avatar = snapped(Frame { width: 50., height: 50., ..frame }, scale);
            assert_eq!(placed.y, avatar.y);
            assert_eq!(placed.x + placed.width, ((60. - offset) * scale).round() / scale);
            if offset < 21. {
                assert_eq!(placed.y + placed.height, ((21. - offset) * scale).round() / scale);
            }
        }
    }
}

#[test]
fn tall_text_keeps_retina_resolution_within_the_bitmap_budget() {
    for (size, hosted) in [([300., 4180.], true), ([280., 4655.], false)] {
        assert!(!tall_text(size, 1., hosted));
        assert!(tall_text(size, 2., hosted));
        assert!(!tall_text([size[0], 4090.], 2., hosted));
        assert!(tall_text([size[0], 4090.5], 2., hosted));
        assert!(!tall_text([1022., 4090.5], 2., hosted));
        assert!(!tall_text([f64::INFINITY, size[1]], 2., hosted));
    }
    assert!(!tall_text([100., 16379.], 2., false));
    assert!(tall_text([100., 16379.], 2., true));
}

#[test]
fn only_direct_app_paragraphs_request_strips_at_retina_scale() {
    use crate::page::{host::tests::{hosted_document, hosted_untrusted_document}, motion_tests::test_document};
    let doc = test_document(r#"ScrollView { Text("First\nLast").frame(width: 280, height: 4900).selectable() }"#);
    for (page, trusted) in [(hosted_document(&doc, 1), true), (hosted_untrusted_document(&doc, 1), false)] {
        for scale in [1., 2.] {
            let tree = crate::page::with_display(page, |s, labels| {
                labels.direct = true;
                Presenter::default().collect_frame(s, scale, &mut None, Some(labels))
            }).flatten().unwrap();
            let text = tree.nodes.iter().map(|(_, node)| node).find(|n| n.style.kind == 9).unwrap();
            assert_eq!(text.style.frame[3], 4900.);
            assert_eq!(text.style.flags & TILED_TEXT != 0, trusted && scale == 2.);
        }
        assert!(crate::free(page));
    }
}

#[test]
fn tiled_text_and_edit_count_keep_separate_flags() {
    use crate::page::{Output, host::tests::hosted_document, motion_tests::{change_slot, test_document}, step};
    extern "C" fn accept(_: usize, _: u32, _: u64, _: u64, _: u32, _: &Style, _: *const u8, _: usize, _: *const u64, _: usize) -> bool {
        true
    }
    let enable_direct = |page: u64| {
        let mut w = b"LPS1LPI1\x06\x03\0\0\0\x05\x06\0\0\0render\x06\x08\0\0\0".to_vec();
        for n in [320_i64, 400, 0, 1, 2, 1 << 25, 0, 1] {
            w.push(3);
            w.extend_from_slice(&n.to_le_bytes());
        }
        w.extend([6, 0, 0, 0, 0]);
        let answer = step(page, Some(&w), Output::Advance);
        assert_eq!(answer.state, crate::DONE);
        if answer.id != 0 { assert!(crate::free(answer.id)); }
    };
    let flags_of = |handle: u64, page: u64, scale: f64| {
        assert!(present(handle, page, scale, 0, accept).is_some());
        let state = find::<Mutex<Presenter>>(handle).unwrap();
        let state = state.lock().unwrap();
        let text = state.previous.nodes.iter().map(|(_, node)| node).find(|n| n.style.kind == 9).unwrap();
        assert_ne!(text.style.flags & SHAPED_TEXT, 0);
        text.style.flags
    };
    let doc = test_document(r#"state body = "One"
        Text(body).frame(width: 200, height: 24)"#);
    let page = hosted_document(&doc, 1);
    enable_direct(page);
    let handle = open_with_controls(true).id;
    let first = flags_of(handle, page, 2.);
    assert_eq!(first & (TILED_TEXT | CHANGING_TEXT), 0);
    change_slot(page, 1., crate::Input::Text("Two"));
    let second = flags_of(handle, page, 2.);
    assert_eq!(second & TILED_TEXT, 0);
    assert_eq!(second & CHANGING_TEXT, 0);
    change_slot(page, 2., crate::Input::Text("Three"));
    let third = flags_of(handle, page, 2.);
    assert_eq!(third & TILED_TEXT, 0);
    assert_ne!(third & CHANGING_TEXT, 0);
    assert!(crate::free(handle) && crate::free(page));

    let tall = test_document(r#"state body = "First\nLast"
        ScrollView { Text(body).frame(width: 280, height: 4900).selectable() }"#);
    let page = hosted_document(&tall, 1);
    enable_direct(page);
    let handle = open_with_controls(true).id;
    let first = flags_of(handle, page, 2.);
    assert_ne!(first & TILED_TEXT, 0);
    assert_eq!(first & CHANGING_TEXT, 0);
    let shrunk = flags_of(handle, page, 1.);
    assert_eq!(shrunk & TILED_TEXT, 0);
    assert_eq!(shrunk & CHANGING_TEXT, 0);
    let grown = flags_of(handle, page, 2.);
    assert_ne!(grown & TILED_TEXT, 0);
    assert_eq!(grown & CHANGING_TEXT, 0);
    change_slot(page, 1., crate::Input::Text("Second\nLast"));
    let edited = flags_of(handle, page, 2.);
    assert_ne!(edited & TILED_TEXT, 0);
    assert_eq!(edited & CHANGING_TEXT, 0);
    change_slot(page, 2., crate::Input::Text("Third\nLast"));
    let twice = flags_of(handle, page, 2.);
    assert_ne!(twice & TILED_TEXT, 0);
    assert_ne!(twice & CHANGING_TEXT, 0);
    assert!(crate::free(handle) && crate::free(page));
}

#[test]
fn direct_labels_request_the_measured_layout_only_for_styled_text() {
    use crate::page::{host::tests::hosted_document, motion_tests::test_document};
    let page = hosted_document(&test_document(r#"VStack {
        Text("Plain")
        Text("Heavy").fontWeight(.bold)
        Text("Aligned").textAlign(.center)
        Text("Wrapped").lineLimit(2)
        Text("Marked").markdown().selectable()
        Text("Centered").frame(height: 32)
        Text("Part").glyphRange(0, 2)
        Text("Mono").monospaced()
        Text("12:30").monospaced("digits")
        Text("Later").firstLineIndent(20)
        Text("Later").firstLineIndent(30)
        Text("169").fontFeatures(["cv09"])
        Text("Two\nlines").font(size: 8)
        Text("Changing").contentTransition("textMorph")
        Text("Waiting").contentTransition("")
        Text("Pushing").contentTransition("push")
    }"#), 1);
    let tree = crate::page::with_display(page, |s, labels| {
        labels.direct = true;
        Presenter::default().collect_frame(s, 2., &mut None, Some(labels))
    }).flatten().unwrap();
    let texts: Vec<_> = tree.nodes.iter().map(|(_, n)| n).filter(|n| n.style.kind == 9).collect();
    let flags: Vec<_> = texts.iter().map(|n| n.style.flags & SHAPED_TEXT != 0).collect();
    assert_eq!(flags, [[false].as_slice(), &[true; 15]].concat());
    assert_ne!(texts[9].look, texts[10].look);
    assert!(crate::free(page));
}

#[test]
fn a_direct_token_field_shows_what_is_typed_after_its_chips() {
    use crate::page::motion_tests::test_document;
    let typed = |tokens: &str, direct: bool| {
        let body = format!(r#"state text = "tay"
        TokenField("To", text: $text, tokens: {tokens}).frame(width: 240, height: 40)"#);
        let page = loop_tests::native_progress_page(&test_document(&body));
        let tree = crate::page::with_display(page, |s, labels| {
            labels.direct = direct;
            Presenter::default().collect_frame(s, 2., &mut None, Some(labels))
        }).flatten().unwrap();
        let shown: Vec<_> = tree.nodes.iter().map(|(_, n)| n).filter(|n| n.style.kind == 9 && n.name == "tay").map(|n| n.style.frame[0]).collect();
        assert!(crate::free(page));
        shown
    };
    let (alone, beside) = (typed("[]", true), typed(r#"[["id": 1, "title": "Ann"]]"#, true));
    assert_eq!((alone.len(), beside.len()), (1, 1));
    assert!(beside[0] > alone[0] + 20.);
    assert!(typed("[]", false).is_empty());
}

#[test]
fn direct_path_text_uses_measured_paint_tracks_motion_and_asks_for_no_frames() {
    use crate::page::{host::tests::hosted_document, motion_tests};
    let page = motion_tests::hosted(hosted_document(&motion_tests::test_document(r#"
        ZStack {
            Text("Around").frame(width: 140, height: 100).alongPath(rect: [0, 0, 120, 80], radius: 16, speed: 18)
        }.frame(width: 200, height: 160)
    "#), 1));
    let display = std::cell::Cell::new(0);
    let render = |flags: i64| {
        let mut w = vec![b'L', b'P', b'S', b'1', b'L', b'P', b'I', b'1', 6, 3, 0, 0, 0, 5, 6, 0, 0, 0];
        w.extend_from_slice(b"render");
        w.extend([6, 8, 0, 0, 0]);
        for n in [200, 160, 0, 1, 2, flags, 0, 1] {
            w.push(3);
            w.extend_from_slice(&n.to_le_bytes());
        }
        w.extend([6, 0, 0, 0, 0]);
        let answer = crate::page::step(page, Some(&w), crate::page::Output::Advance);
        assert_eq!(answer.state, crate::DONE);
        if answer.id != 0 { assert!(crate::free(answer.id)); }
    };
    render(1 << 25);
    assert_eq!(crate::border::loom_ca_present(&display, page, 2., false, 0, Some(slide_tests::accept), 0., std::ptr::null(), 0), 1);
    assert_eq!(crate::border::loom_ca_present(&display, page, 2., false, 0, Some(slide_tests::accept), 0., std::ptr::null(), 0), 0);
    let look = {
        let state = find::<Mutex<Presenter>>(display.get()).unwrap();
        let state = state.lock().unwrap();
        let text = state.previous.nodes.iter().map(|(_, n)| n).find(|n| n.style.kind == 9).unwrap();
        assert_ne!(text.style.flags & SHAPED_TEXT, 0);
        text.look
    };
    assert_eq!(crate::page::motion_tests::schedule(page), (false, f64::INFINITY));
    render((1 << 25) | 4);
    assert_eq!(crate::border::loom_ca_present(&display, page, 2., false, 0, Some(slide_tests::accept), 0., std::ptr::null(), 0), 1);
    let calm_look = {
        let state = find::<Mutex<Presenter>>(display.get()).unwrap();
        let state = state.lock().unwrap();
        state.previous.nodes.iter().map(|(_, n)| n).find(|n| n.style.kind == 9).unwrap().look
    };
    assert_ne!(calm_look, look);
    assert_eq!(crate::page::motion_tests::schedule(page), (false, f64::INFINITY));
    assert!(crate::free(display.get()) && crate::free(page));
}

#[test]
fn only_rich_labels_request_their_runs() {
    use crate::page::{host::tests::hosted_document, motion_tests::test_document};
    let page = hosted_document(&test_document(r#"VStack {
        Text("Plain")
        Text("[Open](target)").markdown()
        Text(spans: [["text": "Label", "bold": true]])
        Text { Span("+5").badge(.accent); Span(" points") }
        Text { Span("+5").badge(.separator); Span(" points") }
        Text(spans: [["text": "7"]]).counter()
    }"#), 1);
    let tree = crate::page::with_display(page, |s, labels| {
        labels.direct = true;
        Presenter::default().collect_frame(s, 2., &mut None, Some(labels))
    }).flatten().unwrap();
    let texts: Vec<_> = tree.nodes.iter().map(|(_, n)| n).filter(|n| n.style.kind == 9).collect();
    assert!(texts.iter().map(|n| n.style.flags & SHAPED_TEXT != 0).eq([false, true, true, true, true, true]));
    assert!(texts[3].look != 0 && texts[4].look != 0 && texts[3].look != texts[4].look);
    assert!(crate::free(page));
}

#[test]
fn a_text_keeps_its_measured_points_at_every_interface_scale() {
    use crate::page::{host::tests::hosted_document, motion_tests::test_document};
    for (padding, inset) in [("", 0.), (".padding(h: 6)", 12.)] {
        let labels: String = (25..40).map(|w| format!("Text(\"{w}\").frame(width: {w}, height: 16){padding}\n")).collect();
        let page = hosted_document(&test_document(&format!("VStack(alignment: .leading) {{ {labels} }}.padding(leading: 16.5)")), 1);
        for scale in [1., 1.1, 1.25, 1.75, 2., 2.1, 2.2, 2.5, 3., 3.5, 4.] {
            let tree = crate::page::with_display(page, |s, labels| Presenter::default().collect_frame(s, scale, &mut None, Some(labels)))
                .flatten().unwrap();
            let texts: Vec<_> = tree.nodes.iter().map(|(_, n)| n).filter(|n| n.style.kind == 9).collect();
            assert_eq!(texts.len(), 15);
            for text in texts {
                let (asked, width) = (text.name.parse::<f64>().unwrap() - inset, text.style.frame[2]);
                assert!(width + 1e-6 >= asked && width < asked + 2. / scale, "{asked} at {scale}: {width}");
                assert!((width * scale - (width * scale).round()).abs() < 1e-6, "{asked} at {scale}: {width}");
            }
        }
        assert!(crate::free(page));
    }
}

#[test]
fn static_content_rounds_opposite_edges_at_the_backing_scale() {
    let frame = Frame { x: -1.5, y: 2.25, width: 3.75, height: 2.25 };
    let one = snapped(frame, 1.);
    assert_eq!([one.x, one.y, one.width, one.height], [-2., 2., 4., 3.]);
    let two = snapped(frame, 2.);
    assert_eq!([two.x, two.y, two.width, two.height], [-1.5, 2.5, 4., 2.]);
}

#[test]
fn shadow_group_wraps_element_fill_nested_groups_and_children_only() {
    use loom_runtime::display::Command;
    use loom_runtime::identity::InstanceId;
    use loom_runtime::model::TableRange;
    use loom_runtime::session::Instance;
    let make_instance = |id: u64, parent: Option<u32>| Instance {
        identity: InstanceId(id),
        row_key: None,
        row_index: None,
        node: loom_runtime::model::NodeId(0),
        kind: Kind::VStack as u8,
        parent,
        properties: TableRange::default(),
        locals: TableRange::default(),
    };
    let instances = [
        make_instance(1, None),
        make_instance(2, Some(0)),
        make_instance(3, Some(1)),
        make_instance(4, Some(0)),
    ];
    let shell = Shell { frame: Frame { x: 0., y: 0., width: 40., height: 40. }, radii: [8.; 4], smooth: false };
    let fill = Step::Fill { shell, color: [1.; 4] };
    let commands = [
        Command { element: 1, instance: 1, step: Step::Shadow { shell, offset: [0., 1.], radius: 3., color: [0., 0., 0., 0.18] } },
        Command { element: 1, instance: 1, step: fill },
        Command { element: 2, instance: 2, step: Step::Group { effect: Effect::Opacity(0.5), end: 4 } },
        Command { element: 2, instance: 2, step: fill },
        Command { element: 3, instance: 3, step: fill },
    ];
    assert_eq!(shadow_group_end(&commands, &instances, 1, commands.len(), 1), 4);
    assert_eq!(shadow_group_end(&commands, &instances, 1, 3, 1), 3);
    assert_eq!(shadow_group_end(&commands, &instances, 4, commands.len(), 1), 4);
}

#[test]
fn uniform_radius_accepts_masked_corners_and_rejects_mixed_radii() {
    assert_eq!(uniform_radius([0.; 4]), Some(0.));
    assert_eq!(uniform_radius([8.; 4]), Some(8.));
    assert_eq!(uniform_radius([4., 0., 0., 4.]), Some(4.));
    assert_eq!(uniform_radius([0., 4., 4., 0.]), Some(4.));
    assert_eq!(uniform_radius([10., 10., 0., 0.]), Some(10.));
    assert_eq!(uniform_radius([12., 12., 4., 12.]), None);
}

#[test]
fn scroll_overlays_follow_the_display_policy_without_moving_outer_overlays() {
    use crate::page::motion_tests;
    extern "C" fn accept(_: usize, _: u32, _: u64, _: u64, _: u32, _: &Style, _: *const u8, _: usize, _: *const u64, _: usize) -> bool { true }
    let page = motion_tests::test_page(r##"VStack {
        Rect().frame(width: 10, height: 10).fill("#ff0000").aboveNatives()
        ScrollView { Rect().frame(width: 40, height: 110).fill("#00ff00").aboveNatives() }.frame(width: 100, height: 90)
    }"##);
    let handle = open();
    for (enabled, count) in [(false, 1), (true, 2), (false, 1)] {
        assert_eq!(present_raised(handle.id, page, 2., enabled, 0, accept, None), Some(1));
        let state = find::<Mutex<Presenter>>(handle.id).unwrap();
        let shown = state.lock().unwrap();
        let upper = shown.previous.nodes.iter().find(|(id, _)| *id == UPPER_ROOT).unwrap();
        assert_eq!(upper.1.children.len(), count);
    }
    assert!(crate::free(handle.id) && crate::free(page));
}

#[test]
fn content_below_and_above_natives_has_its_own_root_and_a_pattern_holds_its_paper() {
    type Seen = (u32, u64, u32, u32, usize);
    static SEEN: Mutex<Vec<Seen>> = Mutex::new(Vec::new());
    extern "C" fn note(_: usize, event: u32, id: u64, _: u64, _: u32, style: &Style, _: *const u8, _: usize, _: *const u64, count: usize) -> bool {
        SEEN.lock().unwrap().push((event, id, style.kind, style.flags, count));
        true
    }
    let hex = "4c4f4f4d06000d0006636f6c6f727309696e74656e73697479077061747465726e0b7061747465726e53697a6504747970650723666630303030072330306666303007233030303066660570617065720977616c6c70617065720a746f704c656164696e670723666666666666010501020304050000000000081100030a0003c8010b0003a0014b000800060305060507050803640509060203500350050a000200020200050bed000201001100030a0003280b0003281100050c001100030a00033c0b00033c11000506001100040a0003500b00035011000507c90002001100040a0003140b00031411000508c90002000200060200050b0a0003780b0003781100050c130003102a0002030304050200010200050b03010206070000070000";
    let page = crate::page::motion_tests::page(hex);
    let id = open();
    assert_eq!(present(id.id, page, 2., 0, note), Some(1));
    let seen = SEEN.lock().unwrap();
    let children = |root| seen.iter().filter(|e| e.0 == 3 && e.1 == root).map(|e| e.4).sum::<usize>();
    assert_eq!(ROOTS.map(children), [2, 1, 1]);
    let count = |kind| seen.iter().filter(|e| e.0 == 3 && e.2 == kind).map(|e| e.4).collect::<Vec<_>>();
    assert_eq!(count(42), [1]);
    assert_eq!(count(4), [1, 2]);
    let clips: Vec<_> = seen.iter().filter(|e| e.0 == 2 && e.2 == 4).map(|e| e.3 & 2).collect();
    assert_eq!(clips, [2, 0]);
    drop(seen);
    let whole = with_page_snapshot(page, |s| s.session.instances()[0].node.0).unwrap();
    for (element, roots) in [(Some((whole, 0)), [0, 0, 0]), (Some((u32::MAX - 1, 0)), [2, 1, 1]), (None, [2, 1, 1])] {
        SEEN.lock().unwrap().clear();
        assert_eq!(route(id.id, page, 0, element), Some(()));
        assert!(present(id.id, page, 2., 0, note).is_some());
        let state = find::<Mutex<Presenter>>(id.id).unwrap();
        let state = state.lock().unwrap();
        let children = |root| state.previous.nodes.iter().find(|(id, _)| *id == root).map_or(0, |(_, node)| node.children.len());
        assert_eq!(ROOTS.map(children), roots);
        assert_eq!([UPPER_ROOT - 1, UPPER_ROOT - 2].map(children), if roots[0] == 0 { [3, 2] } else { [0, 0] });
    }
    assert!(route(id.id, page, MOST_ROUTES, Some((whole, 0))).is_none());
    assert!(crate::free(id.id) && crate::free(page));
}

#[test]
fn panel_packets_resolve_corners_and_fade_changes() {
    let page = crate::page::motion_tests::test_page(r#"VStack {
        Rect().frame(width: 84, height: 40).cornerRadius(28).cornerRadius(bottomLeading: 0, curve: "continuous").backdrop(material: "menu", edge: "material")
        Rect().frame(width: 82, height: 40).backdrop(material: "variableBlur", blur: 999, fade: "top", edgeSize: 80)
        Rect().frame(width: 80, height: 40).backdrop(material: "variableBlur", blur: -2, fade: "bottom", edgeSize: 0)
        Rect().frame(width: 78, height: 40).backdrop(material: "glass")
    }"#);
    crate::page::with_display(page, |s, labels| {
        let limit = loom_runtime::display::MotionLimits::of(s.session.trust()).blur;
        let tree = Presenter::default().collect_frame(s, 2., &mut None, Some(labels)).unwrap();
        let panel = |width| {
            let n = &tree.nodes.iter().find(|(_, n)| n.style.kind == 40 && n.style.frame[2] == width).unwrap().1;
            labels.label(n.resource_instance).unwrap()
        };
        let number = |bytes: &[u8]| f64::from_le_bytes(bytes[..8].try_into().unwrap());
        let material = panel(84.);
        assert_eq!(number(material), 20.);
        assert_eq!(&material[8..12], &[11, 1, 0, 1]);
        assert_eq!(&material[12..14], &[0, 0]);
        assert_eq!(&material[18..22], b"menu");
        assert_eq!(number(&material[22..]), 20.);
        assert_eq!(material[30], 11);
        for (width, blur, edge, flags) in [(82., limit, 40., 7), (80., 0., 1., 6)] {
            let fade = panel(width);
            assert_eq!(fade[11], 2);
            assert_eq!(number(&fade[12..]), blur);
            assert_eq!(number(&fade[20..]), edge);
            assert_eq!(fade[28], flags);
        }
        assert_eq!(panel(78.)[11], 0);
    }).unwrap();
    assert!(crate::free(page));
}

#[test]
fn panel_packets_skip_unchanged_masks_and_filters() {
    let page = crate::page::motion_tests::test_page(r#"Rect().frame(width: 80, height: 40).backdrop(material: "variableBlur", blur: 10)"#);
    with_page_snapshot(page, |s| {
        let mut style = Style { kind: 40, flags: glass::MATERIAL, frame: [0., 0., 80., 40.], args: [10., 40., 0., 2., 0., 0.], ..Style::default() };
        let previous = style.clone();
        let packet = |style: &mut Style| crate::page::host::panel(&s, 0, style, Some(&previous)).unwrap();
        style.frame[2] += 20.;
        assert_eq!(packet(&mut style)[28], 0);
        style.frame[3] += 10.;
        assert_eq!(packet(&mut style)[28], 4);
        style.args[0] = 8.;
        assert_eq!(packet(&mut style)[28], 6);
        style.frame[3] = 5000.;
        let mask = packet(&mut style);
        assert_eq!(f64::from_le_bytes(mask[29..37].try_into().unwrap()), 0.75);
        assert_eq!(f64::from_le_bytes(mask[37..45].try_into().unwrap()), 2048.);
        assert_eq!(u32::from_le_bytes(mask[45..49].try_into().unwrap()), 2);
        assert_eq!(u32::from_le_bytes(mask[49..53].try_into().unwrap()), 4096);
    }).unwrap();
    assert!(crate::free(page));
}

#[test]
fn a_displacement_surface_contains_its_map_on_the_first_frame() {
    extern "C" fn accept(_: usize, _: u32, _: u64, _: u64, _: u32, _: &Style, _: *const u8, _: usize, _: *const u64, _: usize) -> bool {
        true
    }
    let page = crate::page::motion_tests::page("4c4f4f4d04000700076368616e6765640c646973706c6163656d656e74086d6174657269616c04626c7572072338303930666607236666393930300001010100010c0005020100080500032207060003120100080a000300070b0003040c030302040003110003110005050a0003400b000330000200030a0003c0010b0003a00157010001000200011100050601010200000700");
    let id = open();
    assert_eq!(present(id.id, page, 2., 0, accept), Some(1));
    let state = find::<Mutex<Presenter>>(id.id).unwrap();
    let state = state.lock().unwrap();
    let nodes = &state.previous.nodes;
    let (_, lens) = nodes.iter().find(|(_, n)| n.style.kind == 44).unwrap();
    let [map] = lens.children.as_slice() else { panic!() };
    let (_, child) = nodes.iter().find(|(id, _)| id == map).unwrap();
    assert_eq!(child.style.frame[2..], [32., 24.]);
    assert_eq!(lens.style.args[..4], child.style.frame);
    assert_eq!(lens.style.radii[..2], [9., 2.]);
    crate::page::with_display(page, |s, labels| {
        let bytes = labels.label(lens.resource_instance).unwrap();
        assert_eq!(bytes[11], 3);
        assert_eq!(bytes[28], 3);
        let mut style = lens.style.clone();
        let packet = |old: &Style| crate::page::host::panel(&s, lens.instance, &mut lens.style.clone(), Some(old)).unwrap()[28];
        assert_eq!(packet(&style), 0);
        style.radii[0] = 12.;
        assert_eq!(packet(&style), 1);
        style.radii[1] = 4.;
        assert_eq!(packet(&style), 3);
    }).unwrap();
    drop(state);
    assert!(crate::free(id.id) && crate::free(page));
}

#[test]
fn named_materials_and_a_fading_blur_use_the_mac_surface_while_a_plain_blur_keeps_its_filters() {
    extern "C" fn accept(_: usize, _: u32, _: u64, _: u64, _: u32, _: &Style, _: *const u8, _: usize, _: *const u64, _: usize) -> bool {
        true
    }
    let page = crate::page::motion_tests::page("4c4f4f4d06000700076368616e676564086d6174657269616c09756c7472614461726b04626c7572086564676553697a650c7661726961626c65426c7572030102010402050200010101000000040200030a000380010b00038001570008000503000200030a000380010b00038001570008010308000200030a000380010b0003800157000802031405060000000003000102030000070000");
    let id = open();
    assert_eq!(present(id.id, page, 2., 0, accept), Some(1));
    let state = find::<Mutex<Presenter>>(id.id).unwrap();
    let state = state.lock().unwrap();
    let kinds: Vec<_> = state.previous.nodes.iter().filter(|(id, _)| !is_root(*id)).map(|(_, node)| node.style.kind).collect();
    assert_eq!(kinds, [40, 23, 40]);
    drop(state);
    assert!(crate::free(id.id) && crate::free(page));
}

#[test]
fn a_round_button_paints_its_own_disc_so_an_icon_can_be_cut_out_of_it() {
    extern "C" fn accept(_: usize, _: u32, _: u64, _: u64, _: u32, _: &Style, _: *const u8, _: usize, _: *const u64, _: usize) -> bool {
        true
    }
    let page = crate::page::motion_tests::page("4c4f4f4d040004000672656d6f746507233030613630300577686974650000000000021f000700000501760003008d000211000502120005030a0003500b0003500000000001000100000700");
    let id = open();
    assert_eq!(present(id.id, page, 2., 0, accept), Some(1));
    let state = find::<Mutex<Presenter>>(id.id).unwrap();
    let state = state.lock().unwrap();
    let kinds: Vec<_> = state.previous.nodes.iter().filter(|(id, _)| !is_root(*id)).map(|(_, node)| node.style.kind).collect();
    assert_eq!(kinds, [13]);
    drop(state);
    assert!(crate::free(id.id) && crate::free(page));
}

#[test]
fn the_box_of_a_text_field_is_marked_so_the_app_can_leave_it_out() {
    extern "C" fn accept(_: usize, _: u32, _: u64, _: u64, _: u32, _: &Style, _: *const u8, _: usize, _: *const u64, _: usize) -> bool {
        true
    }
    let page = crate::page::motion_tests::page("4c4f4f4d04000500046e616d6501610448696e7405776869746500010105020000000209000321000503250200110005040000000001000100000700");
    let id = open();
    assert_eq!(present(id.id, page, 2., 0, accept), Some(1));
    let state = find::<Mutex<Presenter>>(id.id).unwrap();
    let state = state.lock().unwrap();
    let boxes: Vec<_> = state.previous.nodes.iter().filter(|(_, node)| node.style.kind == 28).map(|(_, node)| node.style.flags & 128).collect();
    assert_eq!(boxes, [128]);
    drop(state);
    assert!(crate::free(id.id) && crate::free(page));
}

#[test]
fn a_moving_round_mask_cuts_an_element_from_outside_or_from_inside() {
    extern "C" fn accept(_: usize, _: u32, _: u64, _: u64, _: u32, _: &Style, _: *const u8, _: usize, _: *const u64, _: usize) -> bool {
        true
    }
    let page = crate::page::motion_tests::page("4c4f4f4d06000c000723666630303030086475726174696f6e096d61736b43757276650a6d61736b4865696768740a6d61736b526164697573096d61736b5769647468056d61736b580863697263756c617207233030666630300a6d61736b496e766572740a746f704c656164696e670206020304050607060203040a0506000000000003110004110005010a0003c8010b0003a0014800080003d00f05080602032803500602030a031006020328035006020314030000110004110005090a0003c8010b0003a0014800080103d00f0508060203280350020602030a0310060203280350000200010200050b020001020000070000");
    let id = open();
    assert_eq!(present(id.id, page, 2., 0, accept), Some(1));
    let state = find::<Mutex<Presenter>>(id.id).unwrap();
    let state = state.lock().unwrap();
    let nodes: Vec<_> = state.previous.nodes.iter().filter(|(id, _)| !is_root(*id)).map(|(_, node)| (node.style.kind, node.style.frame, node.style.radii[0])).collect();
    assert_eq!(nodes.iter().map(|node| node.0).collect::<Vec<_>>(), [4, 28, 21, 28]);
    assert!(nodes[0].1.iter().zip([50., 30., 20., 20.]).all(|(shown, asked)| (shown - asked).abs() < 0.1) && (nodes[0].2 - 5.).abs() < 0.1);
    drop(state);
    assert!(crate::free(id.id) && crate::free(page));
}

#[test]
fn an_element_level_with_a_row_has_a_layer_the_app_can_move() {
    extern "C" fn accept(_: usize, _: u32, _: u64, _: u64, _: u32, _: &Style, _: *const u8, _: usize, _: *const u64, _: usize) -> bool {
        true
    }
    let hex = "4c4f4f4d09000c00016e06626f74746f6d0269640466726f6d02746f046c696e6504656467650723313132323333072366663030303007233030666630300a746f704c656164696e670000010103000002010201060200020002000003000005020c0503040506070006020003110005080a000390030b0003c80100020003110005090a0003280b000328000200031100050a0a0003140b000314000200040200050b0a0003c8010b00033c240501020102100002270006020302030428010001030200030200050b0a000390030b0003c801020004050000070000";
    let page = crate::page::motion_tests::page(hex);
    let id = open();
    let plain = crate::page::motion_tests::page("4c4f4f4d040002000573686f776e00010101000101010000051100020a0003500b0003904e000c00010b0003e802010013000001010f0001260100010200000001030400000700");
    assert!(present(id.id, plain, 2., 0, accept).is_some());
    assert!(crate::free(plain));
    assert_eq!(present(id.id, page, 2., 0, accept), Some(1));
    let state = find::<Mutex<Presenter>>(id.id).unwrap();
    let state = state.lock().unwrap();
    let nodes = &state.previous.nodes;
    let pinned: Vec<_> = nodes.iter().filter(|(_, node)| node.style.kind == PINNED).collect();
    assert_eq!(pinned.iter().map(|(_, node)| node.style.args[1]).collect::<Vec<_>>(), [4096., 8192.]);
    assert_eq!(pinned[0].1.style.args[0], pinned[1].1.style.args[0]);
    assert!(pinned.iter().all(|(_, node)| node.children.len() == 2));
    let page_children = &nodes.iter().find(|(id, _)| *id == 0).unwrap().1.children;
    let rail = nodes.iter().find(|(_, node)| node.style.kind == PIN_SCROLL).unwrap();
    assert_eq!(page_children.len(), 2);
    assert!(page_children.contains(&rail.0));
    assert_eq!(rail.1.children, pinned.iter().map(|(id, _)| *id).collect::<Vec<_>>());
    drop(state);
    let root = with_page_snapshot(page, |s| s.session.instances()[0].node.0).unwrap();
    assert_eq!(route(id.id, page, 0, Some((root, 0))), Some(()));
    assert_eq!(present(id.id, page, 2., 0, accept), Some(1));
    let state = find::<Mutex<Presenter>>(id.id).unwrap();
    let state = state.lock().unwrap();
    let hosted = state.previous.nodes.iter().find(|(id, _)| *id == UPPER_ROOT - 1).unwrap();
    assert_eq!(hosted.1.children.len(), 2);
    assert!(state.previous.nodes.iter().any(|(id, n)| n.style.kind == PIN_SCROLL && n.children.len() == 2 && hosted.1.children.contains(id)));
    drop(state);
    assert!(crate::free(id.id) && crate::free(page));
}

#[test]
fn an_outside_shimmer_has_one_square_band_and_a_separate_corner_path() {
    use crate::page::{host::tests::hosted_document, motion_tests::test_document};

    let page = hosted_document(&test_document(r##"
        VStack {
            Rect().gradient(type: "shimmer", colors: ["#111111", "#eeeeee"], within: [280, 80], at: [30, 20], outside: "#ff0000")
                .cornerRadius(8).frame(width: 120, height: 40)
            Rect().gradient(type: "shimmer", colors: ["#111111", "#eeeeee"]).cornerRadius(4).frame(width: 60, height: 40)
        }
    "##), 1);
    let mut presenter = Presenter::default();
    let tree = crate::page::with_display(page, |s, labels| presenter.collect_frame(s, 2., &mut None, Some(labels)))
        .flatten().unwrap();
    let nodes = || tree.nodes.iter().map(|(_, n)| n);
    assert!(!nodes().any(|n| n.style.kind == 13));
    let bands: Vec<_> = nodes().filter(|n| n.style.kind == 34).collect();
    let [square, rounded] = bands[..] else { panic!() };
    assert_eq!(square.style.radii, [0.; 4]);
    assert_eq!(square.style.args[2..5], [280., 80., 30.]);
    assert_eq!(square.operands[0], 20.);
    assert_eq!(rounded.style.radii, [4.; 4]);
    let corners = nodes().find(|n| n.style.kind == 20).unwrap();
    assert_eq!(corners.style.flags & 6, 6);
    assert_eq!(corners.style.color, [1., 0., 0., 1.]);
    assert!(crate::free(page));
}

#[test]
fn the_media_view_knows_its_own_opacity_and_what_the_display_shows() {
    use crate::page::motion_tests::test_page;
    for clip in ["", ".clip()"] {
        let page = test_page(&format!(r#"
            ScrollView {{
                List(spacing: 0) {{
                    for i in range(20) key i {{
                        ZStack {{
                            Media("badge").frame(width: 16, height: 16).opacity(0.5)
                        }}.frame(height: 32).fillWidth(){clip}.opacity(0.25)
                    }}.rowHeight(32)
                }}
            }}
        "#));
        let mut presenter = Presenter::default();
        let tree = with_page_snapshot(page, |s| presenter.collect(s, 2., &mut None)).flatten().unwrap();
        let mut media = tree.nodes.iter().map(|(_, node)| &node.style).filter(|style| style.kind == 11).peekable();
        assert!(media.peek().is_some());
        for style in media {
            assert_eq!(style.args[..2], [0.5, 0.125], "{clip}");
        }
        assert!(crate::free(page));
    }
}

#[test]
fn hosted_media_is_cut_to_its_own_corners() {
    use crate::page::motion_tests::test_page;
    for (looks, radii, flags) in [
        (".cornerRadius(25).clip()", [25.; 4], 512),
        (".cornerRadius(80)", [25.; 4], 0),
        (".cornerRadius(12, curve: \"continuous\").clip()", [12.; 4], 768),
        (".clip()", [0.; 4], 512),
        ("", [0.; 4], 0),
    ] {
        let page = test_page(&format!(r#"ZStack {{ Media("avatar").frame(width: 50, height: 50){looks} }}"#));
        let mut presenter = Presenter::default();
        let tree = with_page_snapshot(page, |s| presenter.collect(s, 2., &mut None)).flatten().unwrap();
        let media = tree.nodes.iter().map(|(_, node)| &node.style).find(|style| style.kind == 11).unwrap();
        assert_eq!((media.radii, media.flags & 768), (radii, flags), "{looks}");
        assert!(crate::free(page));
    }
}

#[test]
fn a_fade_can_use_the_media_layer_only_when_it_is_the_only_child() {
    use crate::page::motion_tests::test_page;
    for sibling in ["", "Rect().fill(.accent).frame(width: 8, height: 8)"] {
        let page = test_page(&format!(r#"
            ZStack {{
                Media("badge").frame(width: 16, height: 16)
                {sibling}
            }}.opacity(0.5)
        "#));
        let mut presenter = Presenter::default();
        let tree = with_page_snapshot(page, |s| presenter.collect(s, 2., &mut None)).flatten().unwrap();
        let styles = || tree.nodes.iter().map(|(_, node)| &node.style);
        let media = styles().find(|style| style.kind == 11).unwrap();
        assert_eq!(media.args[..2], [1., 0.5]);
        assert_eq!(media.args[2], if sibling.is_empty() { 0.5 } else { 1. });
        assert_eq!(styles().any(|style| style.kind == 5 && style.args[0] == 0.5), !sibling.is_empty());
        assert!(crate::free(page));
    }
}

#[test]
fn animated_media_meters_draw_their_own_progress_without_a_host_control() {
    use crate::page::{Output, host::tests::hosted_document, motion_tests, step};

    let page = motion_tests::hosted(hosted_document(&motion_tests::test_document(r#"
        VStack {
            RadialProgress("remote", progress: 0).frame(width: 40, height: 40)
            RadialProgress("fetching", progress: 0.6, lineWidth: 4, force: true)
                .color(.accent).frame(width: 40, height: 40)
        }
    "#), 1));
    assert_eq!(step(page, Some(&motion_tests::packet(None, None)), Output::Advance).state, crate::DONE);
    let mut presenter = Presenter::default();
    let tree = crate::page::with_display(page, |s, labels| presenter.collect_frame(s, 2., &mut None, Some(labels)))
        .flatten().unwrap();
    let nodes = || tree.nodes.iter().map(|(_, n)| n);
    assert!(!nodes().any(|n| n.style.kind == 13));
    assert!(nodes().any(|n| n.instance == 1 && n.style.kind == VECTOR_BITMAP && n.path.len() > 0));
    assert!(nodes().any(|n| n.instance == 2 && n.style.kind == 20 && n.style.args[..3] == [4., 0., 0.6]));
    assert!(crate::free(page));
}

#[test]
fn the_direct_mac_host_centers_a_single_line_in_the_field() {
    use crate::page::{Output, host::tests::hosted_document, motion_tests, step};

    let page = motion_tests::hosted(hosted_document(&motion_tests::test_document(r#"
        state name = "Anna"
        TextField("First", text: $name).id("first").frame(width: 240, height: 40)
    "#), 1));
    assert_eq!(step(page, Some(&motion_tests::packet(None, None)), Output::Advance).state, crate::DONE);
    let frame = motion_tests::rect(page, "first");
    let mut presenter = Presenter::default();
    presenter.direct_controls = true;
    let tree = crate::page::with_display(page, |s, labels| {
        labels.direct = true;
        presenter.collect_frame(s, 2., &mut None, Some(labels))
    }).flatten().unwrap();
    let label = tree.nodes.iter().find(|(_, n)| n.style.kind == 9 && n.name == "Anna").unwrap();
    let [_, y, _, height] = label.1.style.frame;
    assert_eq!(height, 16.);
    assert_eq!(y + height / 2., frame.y + frame.height / 2.);
    assert!(crate::free(page));
}

#[test]
fn the_suffix_of_a_field_is_drawn_in_the_ink_of_a_hint() {
    use crate::page::{Output, element_into, host::tests::hosted_document, motion_tests, step};

    let page = motion_tests::hosted(hosted_document(&motion_tests::test_document(r#"
        state name = "news"
        VStack { TextField("", text: $name).prefix("@").suffix("bot").frame(width: 240, height: 16)
            TextField("", text: $name).frame(width: 240, height: 16) }
    "#), 1));
    assert_eq!(step(page, Some(&motion_tests::packet(None, None)), Output::Advance).state, crate::DONE);
    let mut presenter = Presenter::default();
    presenter.direct_controls = true;
    let tree = crate::page::with_display(page, |s, labels| {
        labels.direct = true;
        presenter.collect_frame(s, 2., &mut None, Some(labels))
    }).flatten().unwrap();
    let field = |text: &str| tree.nodes.iter().find(|(_, n)| n.style.kind == 9 && n.name == text).unwrap().1.resource_instance;
    assert_eq!(field("news"), 0);
    let mut bytes = [0; 512];
    let answer = element_into(page, field("@newsbot"), &mut bytes);
    assert_eq!(answer.state, crate::DONE);
    let leaf = String::from_utf8_lossy(&bytes[..answer.length]).into_owned();
    let (typed, suffix) = leaf.split_once("@news").and_then(|(_, rest)| rest.rsplit_once("bot")).unwrap();
    assert!(!typed.contains("color") && suffix.contains("color"), "{leaf:?}");
    assert!(crate::free(page));
}

#[test]
fn a_direct_field_keeps_letters_or_digits_of_one_width() {
    use crate::page::{host::tests::hosted_document, motion_tests};

    for (look, flags) in [("", 0), (".monospaced()", FIXED_LETTERS), (".monospaced(\"digits\")", FIXED_DIGITS)] {
        let page = hosted_document(&motion_tests::test_document(&format!(r#"
            state phone = "2025"
            TextField("Phone", text: $phone){look}.frame(width: 240, height: 28)
        "#)), 1);
        let tree = crate::page::with_display(page, |s, labels| {
            labels.direct = true;
            Presenter::default().collect_frame(s, 2., &mut None, Some(labels))
        }).flatten().unwrap();
        let text = tree.nodes.iter().find(|(_, n)| n.style.kind == 9 && n.name == "2025").unwrap();
        assert_eq!(text.1.style.flags & (FIXED_LETTERS | FIXED_DIGITS), flags, "{look}");
        assert!(crate::free(page));
    }
}

#[test]
fn the_hint_of_an_app_field_leaves_room_for_the_caret_and_typed_text_does_not_move() {
    use crate::page::{Output, host::tests::hosted_surface, motion_tests, step};

    for (value, turned, moved) in [("", false, [1., 1., -1.]), ("", true, [371., 1., -371.]), ("Anna", false, [0.; 3]), ("Anna", true, [0.; 3])] {
        let doc = motion_tests::test_document(&format!(r#"
            state name = "{value}"
            TextField("First", text: $name).frame(width: 240, height: 16)
        "#));
        let page = motion_tests::hosted(hosted_surface(&doc, 1, 0));
        assert_eq!(step(page, Some(&motion_tests::packet(None, None)), Output::Advance).state, crate::DONE);
        let mut frames = [false, true].map(|app| {
            motion_tests::use_app_fields(page, app, turned);
            let mut presenter = Presenter::default();
            presenter.direct_controls = true;
            let tree = crate::page::with_display(page, |s, labels| {
                labels.direct = true;
                presenter.collect_frame(s, 2., &mut None, Some(labels))
            }).flatten().unwrap();
            let frame = tree.nodes.iter().find(|(_, n)| n.style.kind == 9).unwrap().1.style.frame;
            frame
        });
        for (edge, by) in frames[0].iter_mut().zip(moved) { *edge += by; }
        assert_eq!(frames[0], frames[1], "{value} {turned}");
        assert!(crate::free(page));
    }
}

#[test]
fn a_field_that_the_host_shows_leaves_its_text_to_the_host() {
    use crate::page::{Output, host::tests::hosted_surface, motion_tests, step};

    let doc = motion_tests::test_document(r#"
        state name = "Anna"
        VStack {
            VStack { TextField("First", text: $name).frame(width: 240, height: 40) }.frame(width: 100, height: 20).cornerRadius(4).clip()
            SearchField("Search", text: $name).frame(width: 240, height: 40)
        }
    "#);
    for (flags, labels_drawn) in [(0, 2), (128, 1)] {
        let page = motion_tests::hosted(hosted_surface(&doc, 1, flags));
        let mut packet = motion_tests::packet(None, None);
        packet[60] = flags as u8;
        assert_eq!(step(page, Some(&packet), Output::Advance).state, crate::DONE);
        let mut presenter = Presenter::default();
        presenter.direct_controls = true;
        let tree = crate::page::with_display(page, |s, labels| {
            labels.direct = true;
            presenter.collect_frame(s, 2., &mut None, Some(labels))
        }).flatten().unwrap();
        assert_eq!(tree.nodes.iter().filter(|(_, n)| n.style.kind == 9 && n.name == "Anna").count(), labels_drawn, "{flags}");
        let (_, clip) = tree.nodes.iter().find(|(_, n)| n.instance == 1).unwrap();
        assert_eq!(clip.children.len(), if flags == 0 { 2 } else { 0 }, "{flags}");
        assert!(crate::free(page));
    }
}

#[test]
fn download_rings_do_not_require_a_host_control_even_without_their_image() {
    use crate::page::{Output, host::tests::hosted_surface, motion_tests, step};

    let doc = motion_tests::test_document(r##"
        state later = false
        VStack {
            RadialProgress("fetching", progress: later ? 0.8 : 0.3, image: "play", lineWidth: 3)
                .background("#00000099").color(.white).frame(width: 40, height: 40)
            RadialProgress("fetching", progress: 0.6, badge: [24, 19, 22, 22], cancelIcon: "stop")
                .background(.accent).frame(width: 40, height: 40)
            RadialProgress("icon", progress: 0, image: "play", cutout: true)
                .background(.accent).frame(width: 40, height: 40)
            Text("Message").frame(width: 90, height: 16)
        }
    "##);
    for (host, flags) in [(1, 0), (1, 1), (15, 0), (15, 1)] {
        let page = motion_tests::hosted(hosted_surface(&doc, host, flags));
        let mut presenter = Presenter::default();
        presenter.direct_controls = true;
        for later in [false, true] {
            let mut packet = motion_tests::packet(Some(later), None);
            packet[33] = 1 + u8::from(later);
            packet[60] = flags as u8;
            assert_eq!(step(page, Some(&packet), Output::Advance).state, crate::DONE);
            let tree = crate::page::with_display(page, |s, labels| presenter.collect_frame(s, 2., &mut None, Some(labels)))
                .flatten().unwrap();
            let nodes = || tree.nodes.iter().map(|(_, n)| n);
            assert!(!nodes().any(|n| n.style.kind == 13));
            assert!(nodes().any(|n| n.style.kind == 9));
            let end = if later { 0.8 } else { 0.3 };
            assert!(nodes().any(|n| n.instance == 1 && n.style.kind == 20 && n.style.args[..3] == [3., 0., end]));
            assert!(nodes().any(|n| n.instance == 2 && n.style.kind == VECTOR_BITMAP && n.style.flags & 4 != 0));
            assert_eq!(nodes().filter(|n| n.style.kind == 27 && n.name == "destinationOut").count(), 2);
            assert_eq!(nodes().filter(|n| n.style.kind == particles::IMAGE).count(), if host == 15 { 2 } else { 0 });
        }
        assert!(crate::free(page));
    }
}

#[test]
fn static_meters_keep_their_disc_glyph_and_partial_arc_as_paths() {
    use crate::page::{Output, host::tests::hosted_document, motion_tests, step};

    let page = motion_tests::hosted(hosted_document(&motion_tests::test_document(r##"
        VStack {
            RadialProgress("remote", progress: 0, animated: false, twist: false)
                .background("#00000099").color(.white).frame(width: 40, height: 40)
            RadialProgress("impossible", progress: 0.6, lineWidth: 4, twist: false, animated: false, force: true)
                .color(.accent).frame(width: 180, height: 180)
        }
    "##), 1));
    assert_eq!(step(page, Some(&motion_tests::packet(None, None)), Output::Advance).state, crate::DONE);
    let mut presenter = Presenter::default();
    let tree = crate::page::with_display(page, |s, labels| presenter.collect_frame(s, 2., &mut None, Some(labels)))
        .flatten().unwrap();
    let nodes = || tree.nodes.iter().map(|(_, n)| n);
    assert!(!nodes().any(|n| n.style.kind == 13));
    assert!(nodes().any(|n| n.instance == 1 && n.style.kind == VECTOR_BITMAP && n.style.flags & 4 != 0));
    assert!(nodes().any(|n| n.instance == 1 && n.style.kind == VECTOR_BITMAP && n.style.flags & 8 != 0 && n.path.len() > 0));
    assert!(nodes().any(|n| n.instance == 2 && n.style.kind == VECTOR_BITMAP && n.style.args[0] == 4. && n.style.args[5] == 2.));
    assert!(crate::free(page));
}

#[test]
fn loading_charts_share_a_single_gradient_across_the_legend_and_bars() {
    use crate::page::{host::tests::hosted_document, motion_tests::test_document};
    let page = hosted_document(&test_document(r#"
        Chart(type: .line, series: [], x: [], loading: true, skeletonSeries: 3)
            .fillWidth().frame(height: 338)
    "#), 1);
    let mut presenter = Presenter::default();
    let tree = crate::page::with_display(page, |s, labels| presenter.collect_frame(s, 2., &mut None, Some(labels)))
        .flatten().unwrap();
    let nodes = || tree.nodes.iter().map(|(_, n)| n);
    assert!(!nodes().any(|n| n.style.kind == 13));
    let mask = nodes().find(|n| n.style.kind == 33).unwrap();
    assert!(mask.children.len() >= 17);
    assert_eq!(mask.style.color, [0.06, 0.12, 0.06, 1.]);
    assert_eq!(mask.style.args, [-1., -0.5, 0., 1., 1.5, 2.]);
    assert!(crate::free(page));
}

#[test]
fn pie_sectors_keep_their_paths_and_center_labels() {
    use crate::page::{host::tests::hosted_document, motion_tests::test_document};
    let page = hosted_document(&test_document(r##"
        PieChart([["id": 1, "count": 3, "color": "#3478F6"], ["id": 2, "count": 1, "color": "#e75b5b"]], text: "1.2 GB").borderColor(.background).lineWidth(1).color(.text).tint(.white).frame(width: 300, height: 200)
    "##), 1);
    let mut presenter = Presenter::default();
    let tree = crate::page::with_display(page, |s, labels| presenter.collect_frame(s, 2., &mut None, Some(labels)))
        .flatten().unwrap();
    let nodes = || tree.nodes.iter().map(|(_, n)| n);
    assert!(!nodes().any(|n| n.style.kind == 13));
    assert!(nodes().any(|n| n.style.kind == 9 && n.name == "G"));
    assert_eq!(nodes().filter(|n| n.style.kind == 21 && n.path.len() == 3).count(), 2);
    assert_eq!(nodes().filter(|n| n.style.kind == 16 && n.stops.len() == 5).count(), 2);
    assert!(crate::free(page));
}

#[test]
fn the_color_plane_and_brightness_slider_use_scene_gradients_and_pointer_paths() {
    use crate::page::{host::tests::hosted_document, motion_tests::test_document};
    let page = hosted_document(&test_document(r##"
        ColorPicker(color: "#2481cc").frame(width: 350, height: 122)
    "##), 1);
    let mut presenter = Presenter::default();
    let tree = crate::page::with_display(page, |s, labels| presenter.collect_frame(s, 2., &mut None, Some(labels)))
        .flatten().unwrap();
    let nodes = || tree.nodes.iter().map(|(_, n)| n);
    assert!(!nodes().any(|n| n.style.kind == 13));
    assert!(nodes().any(|n| n.stops.len() == 7));
    assert!(nodes().filter(|n| n.stops.len() == 2).count() >= 2);
    assert_eq!(nodes().filter(|n| n.style.kind == VECTOR_BITMAP && n.style.flags & 12 == 12 && n.style.frame[2] == 12.).count(), 2);
    assert!(nodes().any(|n| n.style.kind == 4 && n.style.flags & 256 != 0 && n.style.args[5] == 2.));
    let bar = nodes().find(|n| n.style.kind == 4 && n.style.flags & 256 != 0).unwrap();
    let gradient = tree.nodes.iter().find(|(id, n)| bar.children.contains(id) && n.stops.len() == 2).unwrap();
    assert_eq!(bar.style.frame, [43., 441., 234., 27.]);
    assert_eq!(bar.style.radii, [13.5; 4]);
    assert_eq!(gradient.1.style.frame, [42., 440., 236., 29.]);
    let discs = nodes().filter(|n| n.style.kind == VECTOR_BITMAP && n.style.flags == 4);
    assert_eq!(discs.map(|n| (n.style.frame[2], n.style.args[5])).collect::<Vec<_>>(), [(40., 2.), (38., 2.)]);
    assert!(!nodes().any(|n| n.style.kind == 4 && n.style.frame[2] == 12.));
    assert!(crate::free(page));
}

#[test]
fn shown_letters_and_their_copies_are_texts_of_their_own() {
    extern "C" fn accept(_: usize, _: u32, _: u64, _: u64, _: u32, _: &Style, _: *const u8, _: usize, _: *const u64, _: usize) -> bool {
        true
    }
    let page = crate::page::host::tests::hosted("4c4f4f4d06001400072366663030303006636f70696573056375727665086475726174696f6e076f7061636974790773616d706c65640573696e63650474657874017905616c70686105636f6c6f7205636f756e7406636f756e74730773706163696e6707776569676874730723303066663030066c696e6561720141014202080203040506070809060a0b0c0d0e0f000000000002030005000005000a0003500b00032812000501480008000801060203020302051003040602030403040602030803100603060006000602030204666666666666f63f051103020602049a9999999999e93f049a9999999999e93f020302060205120513060203000314000000000100010000070000", 1);
    let id = open();
    assert_eq!(present(id.id, page, 2., 0, accept), Some(1));
    let state = find::<Mutex<Presenter>>(id.id).unwrap();
    let state = state.lock().unwrap();
    let texts: Vec<_> = state.previous.nodes.iter().filter(|(_, node)| node.style.kind == 9).map(|(_, node)| node).collect();
    let [head, copy] = texts[..] else { panic!("{} texts", texts.len()) };
    assert_eq!((head.name.as_str(), copy.name.as_str()), ("A", "A"));
    assert_eq!((head.style.color, copy.style.color), ([1., 0., 0., 1.], [0., 1., 0., 1.]));
    assert_eq!(copy.identity, head.identity | 1 << 48);
    assert_eq!(copy.style.frame[1] - head.style.frame[1], -4.);
    let rows = |instance| find::<Vec<u8>>(crate::page::element(page, instance).id).unwrap().to_vec();
    let [first, second] = [head, copy].map(|node| rows(node.instance));
    let count = |rows: &[u8]| u32::from_le_bytes(rows[1..5].try_into().unwrap());
    let text = [&[0, 0, 5][..], &1u32.to_le_bytes(), b"A"].concat();
    let ink = [&[18, 0, 5][..], &7u32.to_le_bytes(), b"#00ff00"].concat();
    assert!(first.windows(text.len()).any(|part| part == text) && !first.windows(ink.len()).any(|part| part == ink));
    assert!(second.ends_with(&[text, ink].concat()));
    let keyframes = [72, 0, 7];
    assert_eq!([&first, &second].map(|rows| count(rows)), [4, 4]);
    assert!(![first, second].iter().any(|rows| rows.windows(3).any(|part| part == keyframes)));
    drop(state);
    assert!(crate::free(id.id) && crate::free(page));
}

#[test]
fn a_page_whose_keyframes_drive_a_control_is_shown() {
    extern "C" fn accept(_: usize, _: u32, _: u64, _: u64, _: u32, _: &Style, _: *const u8, _: usize, _: *const u64, _: usize) -> bool {
        true
    }
    let page = crate::page::host::tests::hosted("4c4f4f4d06000f00086475726174696f6e067265706561740573696e636504746578740574696d6573014101420143036f776e0773616d706c6564072366663030303006706172616d730178057363616c650405010203040504010a030404010c030d010e000000000004030004000005000a0003500b0003284800080003020203020604050605070500050806040300049a9999999999c93f04000000000000e03f04cdccccccccccec3f00030004000005090a0003500b000328480008010302020302060205060507001100040a0003500b0003281200050b480008020302080306020302030403020602030003140000000003000102030000070000", 1);
    let id = open();
    assert_eq!(present(id.id, page, 2., 0, accept), Some(1));
    let state = find::<Mutex<Presenter>>(id.id).unwrap();
    let state = state.lock().unwrap();
    let names: Vec<_> = state.previous.nodes.iter().filter(|(_, node)| node.style.kind == 9).map(|(_, node)| node.name.as_str()).collect();
    assert_eq!(names, ["A", "A"]);
    drop(state);
    assert!(crate::free(id.id) && crate::free(page));
}

#[cfg(test)]
#[path = "../../../runtime/tests/fixtures/motion_reference.rs"]
mod reference;

#[test]
fn a_page_with_a_time_offset_is_shown() {
    extern "C" fn accept(_: usize, _: u32, _: u64, _: u64, _: u32, _: &Style, _: *const u8, _: usize, _: *const u64, _: usize) -> bool {
        true
    }
    let recorded = reference::read(include_bytes!("../../../runtime/tests/fixtures/view-clock.zlib"));
    let page = crate::page::host::tests::hosted(recorded.lines().next().unwrap().strip_prefix("page ").unwrap(), 1);
    let id = open();
    assert_eq!(present(id.id, page, 2., 0, accept), Some(1));
    assert!(crate::free(id.id) && crate::free(page));
}

#[test]
fn the_layer_of_a_text_is_found_by_its_name() {
    extern "C" fn accept(_: usize, _: u32, _: u64, _: u64, _: u32, _: &Style, _: *const u8, _: usize, _: *const u64, _: usize) -> bool {
        true
    }
    let page = crate::page::host::tests::hosted("4c4f4f4d06000f00086475726174696f6e067265706561740573696e636504746578740574696d6573014101420143036f776e0773616d706c6564072366663030303006706172616d730178057363616c650405010203040504010a030404010c030d010e000000000004030004000005000a0003500b0003284800080003020203020604050605070500050806040300049a9999999999c93f04000000000000e03f04cdccccccccccec3f00030004000005090a0003500b000328480008010302020302060205060507001100040a0003500b0003281200050b480008020302080306020302030403020602030003140000000003000102030000070000", 1);
    let id = open();
    let names = with_page_snapshot(page, |s| {
        let list = s.session.instances();
        (0..list.len()).map(|at| (list[at].kind == Kind::Text as u8, list[at].node.0, name(list, at))).collect::<Vec<_>>()
    }).unwrap();
    assert!(names.iter().all(|&(_, node, ordinal)| anchor(id.id, page, node, ordinal).is_none()));
    assert_eq!(present(id.id, page, 2., 0, accept), Some(1));
    let shown = |wanted: bool| names.iter().filter(move |name| name.0 == wanted).map(|&(_, node, ordinal)| anchor(id.id, page, node, ordinal)).collect::<Vec<_>>();
    let found = shown(true);
    for (at, &(_, node, ordinal)) in names.iter().enumerate() {
        let by_name = slide::inside_layers(id.id, page, node, ordinal).unwrap();
        assert_eq!(slide::inside_layers(id.id, page, u32::MAX - 2, at as u32), Some(by_name));
    }
    assert!(slide::inside_layers(id.id, page, u32::MAX - 2, names.len() as u32).is_none());
    assert!(shown(false).iter().all(Option::is_none));
    assert!(names.iter().all(|&(_, node, _)| anchor(id.id, page, node, 4000).is_none()));
    let state = find::<Mutex<Presenter>>(id.id).unwrap();
    let state = state.lock().unwrap();
    let texts: Vec<_> = state.previous.nodes.iter().filter(|(_, node)| node.style.kind == 9).map(|(id, _)| Some(*id)).collect();
    assert_eq!((found.len(), found), (2, texts));
    drop(state);
    assert!(crate::free(id.id) && crate::free(page));
}

#[test]
fn a_row_shown_by_another_host_returns_to_its_list() {
    type Shown = std::collections::BTreeMap<u64, Vec<u64>>;
    static SHOWN: Mutex<Shown> = Mutex::new(Shown::new());
    extern "C" fn keep_order(_: usize, event: u32, id: u64, _: u64, _: u32, _: &Style, _: *const u8, _: usize, _: *const u64, count: usize) -> bool {
        if event == 3 {
            SHOWN.lock().unwrap().insert(id, vec![0; count]);
        }
        true
    }
    let page = crate::page::motion_tests::page("4c4f4f4d06000a0004726f7773072333333636666607236666666666660a746f704c656164696e6708696e66696e69747906626f74746f6d057461626c650c61626f76654e617469766573046b6565700201070208090001010604030203040306030800030101000102000302000003040609000a110003110005020a0003a0010b00032800020001130003100100110003110005030a0003140b0003140013000001020f00012601020103020003020005040b00033c0d00050502010410000227010028010101050d00010100030001060c0003550005060d0005050f0005050107020003020005040d0005050f00050501080900000800080102030200");
    let id = open();
    assert_eq!(present(id.id, page, 2., 0, keep_order), Some(1));
    let picture = |display: u64| {
        let state = find::<Mutex<Presenter>>(display).unwrap();
        let state = state.lock().unwrap();
        fn walk(tree: &Tree, id: u64, by: [f64; 2], out: &mut Vec<(u32, [f64; 4])>) {
            let node = &tree.nodes.iter().find(|(other, _)| *other == id).unwrap().1;
            let frame = node.style.frame;
            let at = [frame[0] + node.style.shift[0] - by[0], frame[1] + node.style.shift[1] - by[1]];
            out.push((node.style.kind, [at[0], at[1], frame[2], frame[3]]));
            for &child in &node.children {
                walk(tree, child, [by[0] + node.style.inner[0], by[1] + node.style.inner[1]], out);
            }
        }
        let mut out = Vec::new();
        for root in ROOTS {
            walk(&state.previous, root, [0.; 2], &mut out);
        }
        out
    };
    let first = picture(id.id);
    let row = with_page_snapshot(page, |s| {
        let list = s.session.instances();
        let node = list.iter().filter(|item| item.kind == Kind::ZStack as u8).map(|item| item.node.0).find(|node| list.iter().filter(|item| item.node.0 == *node).count() == 4);
        node.unwrap()
    }).unwrap();
    for index in [3, 2, 0] {
        let ordinal = (index + 1) << 12;
        let at = with_page_snapshot(page, |s| {
            let list = s.session.instances();
            (0..list.len()).find(|&at| list[at].node.0 == row && name(list, at) == ordinal).unwrap()
        }).unwrap();
        let layers = slide::inside_layers(id.id, page, row, ordinal).unwrap();
        assert!(!layers.is_empty());
        assert_eq!(slide::inside_layers(id.id, page, u32::MAX - 2, at as u32), Some(layers));
        assert_eq!(route(id.id, page, 0, Some((row, (index + 1) << 12))), Some(()));
        assert_eq!(present(id.id, page, 2., 0, keep_order), Some(1));
        assert_ne!(picture(id.id), first);
        assert_eq!(route(id.id, page, 0, None), Some(()));
        assert_eq!(present(id.id, page, 2., 0, keep_order), Some(1));
        assert_eq!(picture(id.id), first);
        let identity = named(page, row, (index + 1) << 12).unwrap();
        assert_eq!(hold(id.id, identity, true), None);
        assert_eq!(present(id.id, page, 2., 0, keep_order), Some(1));
        let (held, rest): (Vec<_>, Vec<_>) = picture(id.id).into_iter().partition(|(kind, _)| *kind == HELD);
        assert_eq!((held.len(), &rest), (1, &first));
        assert!(hold(id.id, identity, true).is_some());
        hold(id.id, identity, false);
        assert_eq!(present(id.id, page, 2., 0, keep_order), Some(1));
        assert_eq!(picture(id.id), first);
    }
    assert!(crate::free(id.id) && crate::free(page));
}

#[test]
fn a_plain_blur_carries_the_opacity_the_turn_and_the_shadow_of_its_element() {
    use loom_runtime::display::{BackdropFilter, Command, Cover, Fade};
    let shell = |x| Shell { frame: Frame { x, y: 8., width: 40., height: 20. }, radii: [4.; 4], smooth: false };
    let plain = BackdropFilter { blur: 12., saturation: 1., brightness: 0., tone: [0.; 4], darken: [0.; 4], tint: [0.; 4], cover: Cover::Plain([1.; 4]), corner: 0. };
    let own = |step| Command { element: 1, instance: 1, step };
    let group = |effect, end| own(Step::Group { effect, end });
    let turn = Affine { a: 0., b: 1., c: -1., d: 0., tx: 30., ty: 0. };
    let shadow = own(Step::Shadow { shell: shell(6.), offset: [0., 2.], radius: 8., color: [0., 0., 0., 0.3] });
    let blur = |x, filter| own(Step::Backdrop { shell: shell(x), filter });
    let read = |commands: &[Command]| own_blur(commands, 0).map(|own| (own.at, own.end, own.opacity, own.turn, own.shadow.is_some()));
    let all = [group(Effect::Transform(turn), 5), group(Effect::Opacity(0.5), 5), shadow, blur(6., plain)];
    assert_eq!(read(&all), Some((3, Some(5), 0.5, Some(turn), true)));
    assert_eq!(read(&all[1..]), Some((2, Some(5), 0.5, None, true)));
    assert_eq!(read(&all[2..]), Some((1, None, 1., None, true)));
    let other = Command { instance: 2, ..all[3] };
    for refused in [
        vec![group(Effect::Opacity(0.5), 5), group(Effect::Transform(turn), 4), blur(6., plain)],
        vec![group(Effect::Opacity(0.5), 5), group(Effect::Blur(3.), 5), blur(6., plain)],
        vec![group(Effect::Opacity(0.5), 5), other],
        vec![shadow, blur(7., plain)],
        vec![shadow, blur(6., BackdropFilter { cover: Cover::Material([1.; 4]), ..plain })],
        vec![shadow, blur(6., BackdropFilter { cover: Cover::Fade(Fade { edge: 9., rises: false }), ..plain })],
        vec![shadow],
    ] {
        assert_eq!(read(&refused), None);
    }
}

#[test]
fn a_filled_element_holds_the_blur_inside_it_and_the_blur_keeps_its_opacity() {
    extern "C" fn accept(_: usize, _: u32, _: u64, _: u64, _: u32, _: &Style, _: *const u8, _: usize, _: *const u64, _: usize) -> bool {
        true
    }
    let page = crate::page::motion_tests::page("4c4f4f4d06000400072366663030303004626c75720723303066663030010102000000000004110003110005010a0003100b000310000200040a0003080b000308570008000308160004000000000000e03f000200030a00030c0b00030c110005030101020000020002030000070000");
    let id = open();
    assert_eq!(present(id.id, page, 2., 0, accept), Some(1));
    let state = find::<Mutex<Presenter>>(id.id).unwrap();
    let state = state.lock().unwrap();
    let nodes = &state.previous.nodes;
    let of = |kind| nodes.iter().filter(|(id, node)| !is_root(*id) && node.style.kind == kind).collect::<Vec<_>>();
    let (blur, holder) = (of(23), of(4));
    assert_eq!((blur.len(), holder.len(), of(5).len()), (1, 1, 0));
    assert_eq!(holder[0].1.children, [blur[0].0]);
    assert_eq!(holder[0].1.style.flags, 2 | 32);
    assert_eq!(blur[0].1.operands, [0.5, 1., 0., 0., 1., 0., 0.]);
    drop(state);
    assert!(crate::free(id.id) && crate::free(page));
}

#[test]
fn a_field_that_stands_for_one_of_the_app_wraps_its_text_and_centers_it_in_a_low_frame() {
    use crate::page::{Output, element_into, host::tests::hosted_document, motion_tests, step};

    let page = motion_tests::hosted(hosted_document(&motion_tests::test_document(r#"
        state name = "A name that is longer than its field"
        state none = ""
        VStack(spacing: 0) { TextField("Auto", text: $name).frame(width: 100, height: 64)
            TextField("Limited", text: $name).lineLimit(1).frame(width: 100, height: 33)
            TextField("Empty", text: $none).lineLimit(3).frame(width: 100, height: 33)
            TextField("Secret", text: $name).secure().frame(width: 100, height: 33)
            TextField("Measured", text: $name).lineLimit(3).font(size: 8).frame(width: 100).frame(minHeight: 48) }
    "#), 1));
    assert_eq!(step(page, Some(&motion_tests::packet(None, None)), Output::Advance).state, crate::DONE);
    let shown = || {
        let mut presenter = Presenter::default();
        presenter.direct_controls = true;
        let tree = crate::page::with_display(page, |s, labels| {
            labels.direct = true;
            presenter.collect_frame(s, 2., &mut None, Some(labels))
        }).flatten().unwrap();
        tree.nodes.iter().filter(|(_, n)| n.style.kind == 9)
            .map(|(_, n)| (n.style.args[2] == 0., n.style.flags & SHAPED_TEXT != 0, n.style.frame[2], n.resource_instance)).collect::<Vec<_>>()
    };
    let wraps: Vec<_> = shown().iter().map(|text| text.0).collect();
    assert_eq!(wraps, [false, false, true, false, true]);
    motion_tests::use_app_fields(page, true, false);
    let texts = shown();
    assert_eq!(texts.iter().map(|text| (text.0, text.1)).collect::<Vec<_>>(), [(true, false), (true, true), (false, false), (false, false), (true, true)]);
    assert_eq!((texts[0].2, texts[1].2), (92., 92.));
    let mut bytes = [0; 512];
    let answer = element_into(page, texts[1].3, &mut bytes);
    assert_eq!(answer.state, crate::DONE);
    let limit = [27, 0, 3, 1, 0, 0, 0, 0, 0, 0, 0];
    assert!(!bytes[..answer.length].windows(limit.len()).any(|part| part == limit));
    assert!(crate::free(page));
}
