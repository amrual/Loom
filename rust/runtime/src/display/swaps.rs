use super::{Shell, Stage};
use crate::{
    hashing::{Map, Set},
    identity::InstanceId,
    layout::{page::PageLayout, tree::{NIL, bit}},
    model::{Frame, TableRange},
};
use loom_motion::{Curve, digit, is_format};
use std::sync::Arc;

const LIMIT: usize = 4096;
pub const TEXT_SWAP_DURATION: f64 = 0.22;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    Left,
    Right,
    Top,
    Bottom,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SwapMove {
    Fade,
    Flip,
    Push(Edge),
    MoveIn(Edge),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SwapPose {
    pub offset: [f64; 2],
    pub opacity: f64,
}

impl Edge {
    fn across(self, [width, height]: [f64; 2]) -> f64 {
        if matches!(self, Self::Left | Self::Right) {
            width
        } else {
            height
        }
    }

    fn pose(self, distance: f64, opacity: f64) -> SwapPose {
        SwapPose {
            offset: match self {
                Self::Left => [-distance, 0.],
                Self::Right => [distance, 0.],
                Self::Top => [0., -distance],
                Self::Bottom => [0., distance],
            },
            opacity: opacity.min(1.),
        }
    }
}

impl SwapMove {
    pub fn poses(self, progress: f64, size: [f64; 2]) -> [SwapPose; 2] {
        let left = 1. - progress;
        let still = |opacity| SwapPose {
            offset: [0.; 2],
            opacity,
        };
        match self {
            Self::Fade => [still(left), still(progress)],
            Self::Flip if progress < 0.5 => [still(1.), still(0.)],
            Self::Flip => [still(0.), still(1.)],
            Self::Push(edge) | Self::MoveIn(edge) => {
                let way = edge.across(size);
                let gone = (way * progress).round();
                let leaves = if matches!(self, Self::Push(_)) { -gone } else { 0. };
                [edge.pose(leaves, 2. * left), edge.pose(way - gone, 2. * progress)]
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transition {
    pub movement: SwapMove,
    pub duration: f64,
    pub eases_out: bool,
}

impl Transition {
    fn new(movement: SwapMove, duration: f64) -> Self {
        Self {
            movement,
            duration,
            eases_out: true,
        }
    }

    fn text(name: &str, old: &str, new: &str, reduced: bool) -> Option<Self> {
        if name.is_empty() || old == new {
            return None;
        }
        Some(match name {
            "pushNumeric" => {
                let (from, to) = (number(old)?, number(new)?);
                if reduced || from == to {
                    return None;
                }
                let edge = if to > from { Edge::Bottom } else { Edge::Top };
                Self::new(SwapMove::Push(edge), 0.2)
            }
            "stream" if reduced => return None,
            "stream" => Self::new(SwapMove::Fade, 0.14),
            "push" | "pushDown" => Self::new(SwapMove::Push(Edge::Bottom), TEXT_SWAP_DURATION),
            "pushUp" => Self::new(SwapMove::Push(Edge::Top), TEXT_SWAP_DURATION),
            _ => Self::new(SwapMove::Fade, TEXT_SWAP_DURATION),
        })
    }

    fn container(name: &str, animation: f64, mirrored: bool) -> Self {
        let seconds = if animation > 0. { animation } else { 0.18 };
        let side = |left: bool| {
            if left != mirrored {
                Edge::Left
            } else {
                Edge::Right
            }
        };
        match name {
            "pushFromLeft" => Self::new(SwapMove::Push(side(true)), seconds),
            "pushFromRight" => Self::new(SwapMove::Push(side(false)), seconds),
            "moveInFromTop" => Self::new(SwapMove::MoveIn(Edge::Bottom), seconds),
            "flipOrFade" => Self::new(SwapMove::Fade, 0.2),
            _ => Self {
                eases_out: name != "fadeWithDefaultTiming",
                ..Self::new(SwapMove::Fade, seconds)
            },
        }
    }

    fn progress(self, elapsed: f64) -> f64 {
        let curve = if self.eases_out { "easeOut" } else { "linear" };
        Curve::named(curve, self.duration, 0.).progress(elapsed)
    }
}

fn number(text: &str) -> Option<f64> {
    let text = text.trim();
    let digits = || text.chars().filter_map(digit);
    digits().next()?;
    let value = digits().fold(0., |value, digit| value * 10. + f64::from(digit));
    let sign = text
        .chars()
        .find(|&c| !is_format(c))
        .is_some_and(|c| matches!(c, '-' | '\u{2212}'));
    Some(if sign { -value } else { value })
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Watched {
    Text { style: Arc<str>, text: Arc<str> },
    Children { style: Arc<str>, animation: f64 },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Motion {
    pub movement: SwapMove,
    pub progress: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Swap {
    pub range: TableRange,
    pub id: u64,
    pub turn: u32,
    pub base: [f64; 2],
    pub shell: Shell,
    pub size: [f64; 2],
    pub motion: Option<Motion>,
    pub snapshot: Option<(Frame, bool)>,
    pub live: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SwapPart {
    pub swap: u32,
    pub id: u64,
    pub range: TableRange,
    pub guarded: bool,
    pub place: [f64; 2],
    pub shown: [f64; 2],
    pub fade: Option<loom_motion::element_transition::EnteringOpacity>,
}

pub(crate) struct Track {
    pub(super) drawn: bool,
    shown: Watched,
    children: Vec<InstanceId>,
    turn: u32,
    active: Option<(Transition, f64)>,
    place: (u32, [f64; 2]),
    outside: bool,
}

impl Track {
    #[cfg(test)]
    fn update(&mut self, next: &Watched, children: Vec<InstanceId>, mirrored: bool, stage: Stage) {
        let mut seen = Set::default();
        self.update_slice(next, &children, &mut seen, mirrored, stage);
    }

    fn update_slice(
        &mut self,
        next: &Watched,
        children: &[InstanceId],
        seen: &mut Set<InstanceId>,
        mirrored: bool,
        stage: Stage,
    ) {
        if self
            .active
            .is_some_and(|(t, start)| stage.time < start || stage.time >= start + t.duration)
        {
            self.active = None;
        }
        let reduced = stage.reduces_motion;
        let same_children = matches!(
            (&self.shown, next),
            (Watched::Children { .. }, Watched::Children { .. })
        ) && self.children.as_slice() == children;
        let found = match (&self.shown, next) {
            (Watched::Text { text: old, .. }, Watched::Text { style, text }) => {
                if old == text {
                    None
                } else {
                    Transition::text(style, old, text, reduced)
                }
            }
            (Watched::Children { .. }, Watched::Children { style, animation }) => {
                if reduced {
                    self.active = None;
                }
                let leaves = if same_children {
                    false
                } else if self.children.len().saturating_mul(children.len()) > 64 {
                    seen.clear();
                    seen.extend(children.iter().copied());
                    self.children.iter().any(|old| !seen.contains(old))
                } else {
                    self.children.iter().any(|old| !children.contains(old))
                };
                let interrupts_flip = self.active.is_some_and(|(t, _)| t.movement == SwapMove::Flip);
                if leaves {
                    self.active = None;
                }
                (leaves && !reduced && !style.is_empty()).then(|| {
                    if style.as_ref() == "flip" || (style.as_ref() == "flipOrFade" && !interrupts_flip) {
                        Transition::new(SwapMove::Flip, 0.4)
                    } else {
                        Transition::container(style, *animation, mirrored)
                    }
                })
            }
            _ => {
                self.active = None;
                None
            }
        };
        if let Some(transition) = found {
            self.active = Some((transition, stage.time));
            self.turn = self.turn.wrapping_add(1);
        }
        if self.shown != *next {
            self.shown = next.clone();
        }
        if !same_children && self.children.as_slice() != children {
            self.children.clear();
            self.children.extend_from_slice(children);
        }
    }
}

#[derive(Default)]
pub(crate) struct Swaps {
    pub(super) table: Vec<Swap>,
    pub(super) parts: Vec<SwapPart>,
    tracks: Map<InstanceId, Track>,
    scratch: Vec<InstanceId>,
    scratch_set: Set<InstanceId>,
}

impl super::Scene {
    pub fn arriving_pose(&self, container: InstanceId) -> Option<SwapPose> {
        if self.native_loops { return None; }
        let swap = self.swaps.table.iter().rev().find(|swap| swap.id == container.0)?;
        let Motion { movement, progress } = swap.motion?;
        Some(movement.poses(progress, swap.size)[1])
    }

    pub fn container_transition(&self, id: InstanceId, at: usize) -> Option<(u32, Option<(SwapMove, f64, bool)>)> {
        if !self.native_loops { return None; }
        let track = self.swaps.tracks.get(&id)?;
        if !track.drawn || !matches!(track.shown, Watched::Children { .. }) { return None; }
        let swap = self.swaps.table.iter().find(|s| s.id == id.0 && s.range.start as usize == at)?;
        Some((swap.turn, track.active.map(|(t, _)| (t.movement, t.duration, t.eases_out))))
    }

    pub fn text_transition(&self, id: InstanceId) -> Option<(SwapMove, f64)> {
        let track = self.swaps.tracks.get(&id)?;
        let (transition, _) = track.active?;
        (track.drawn && matches!(track.shown, Watched::Text { .. })).then_some((transition.movement, transition.duration))
    }
}

impl Swaps {
    pub(super) fn stays_outside(&mut self, id: InstanceId, outside: bool) -> bool {
        let Some(track) = self.tracks.get_mut(&id) else { return false };
        let both = track.outside && outside;
        track.outside = outside && (track.active.is_none() || both);
        both
    }

    pub(super) fn cleanup(&self, id: InstanceId) -> Option<f64> {
        let (transition, start) = self.tracks.get(&id)?.active?;
        Some(start + transition.duration)
    }

    pub(super) fn clear(&mut self) {
        self.table.clear();
        self.parts.clear();
    }

    pub(super) fn begin(&mut self) {
        self.tracks.retain(|_, track| std::mem::take(&mut track.drawn));
    }

    pub(super) fn open(
        &mut self,
        page: &PageLayout,
        element: u32,
        stage: Stage,
        start: usize,
        origin: [f64; 2],
        frame: Frame,
    ) -> Option<(usize, bool)> {
        let watched = page.watched.get(&element)?;
        if self.table.len() >= LIMIT || !stage.time.is_finite() {
            return None;
        }
        let id = page.identity(element);
        let is_children = matches!(watched, Watched::Children { .. });
        self.scratch.clear();
        if is_children {
            page.swapped_children(element, &mut self.scratch);
        }
        let morph = page.text_morph(element);
        if morph.is_some_and(|morph| !morph.streams) {
            return None;
        }
        let mut is_new = false;
        let track = self.tracks.entry(id).or_insert_with(|| {
            is_new = true;
            Track {
                drawn: true,
                shown: match (watched, page.text_morphs.leaving(element)) {
                    (Watched::Text { style, .. }, Some(text)) => Watched::Text { style: style.clone(), text: text.into() },
                    _ => watched.clone(),
                },
                children: self.scratch.clone(),
                turn: 0,
                active: None,
                place: (element, origin),
                outside: false,
            }
        });
        track.drawn = true;
        track.place = (element, origin);
        if morph.is_some() {
            if track.shown != *watched {
                track.shown = watched.clone();
            }
            track.active = None;
        }
        if !is_new || !is_children {
            let mirrored = page.layout.tree.n(element).has(bit::RTL);
            track.update_slice(watched, &self.scratch, &mut self.scratch_set, mirrored, stage);
        }
        let motion = track.active.map(|(transition, start)| Motion {
            movement: transition.movement,
            progress: transition.progress(stage.time - start),
        });
        let height = match watched {
            Watched::Text { text, .. } if text.is_empty() => 0.,
            _ => frame.height,
        };
        self.table.push(Swap {
            range: TableRange {
                start: start as u32,
                count: 0,
            },
            id: id.0,
            turn: track.turn,
            base: page.layer_base(element, origin),
            shell: Shell { frame, radii: [0.; 4], smooth: false },
            size: [frame.width, height],
            motion,
            snapshot: None,
            live: false,
        });
        Some((self.table.len() - 1, motion.is_some()))
    }

    pub(super) fn keep(&mut self, page: &PageLayout, mut swap: Swap, [dx, dy]: [f64; 2]) {
        if let Some(track) = self.tracks.get_mut(&InstanceId(swap.id)) {
            track.drawn = true;
            let (element, [x, y]) = track.place;
            track.place = (element, [x + dx, y + dy]);
            swap.base = page.layer_base(element, track.place.1);
        }
        self.table.push(swap);
    }

    pub(super) fn close(&mut self, index: usize, end: usize, shell: Shell, snapshot: Option<(Frame, bool)>) {
        if let Some(swap) = self.table.get_mut(index) {
            swap.shell = shell;
            swap.snapshot = snapshot;
            swap.range.count = (end as u32).saturating_sub(swap.range.start);
        }
    }
}

impl PageLayout {
    fn swapped_owner(&self, mut at: u32, container: u32) -> Option<(u32, bool)> {
        let (mut child, mut guarded) = (None, false);
        while at != container {
            if at == NIL {
                return None;
            }
            guarded |= self.effects.get(&at).is_some_and(|fx| fx.guarded);
            if !self.layout.tree.n(at).kind.transparent() {
                child = Some(at);
            }
            at = self.layout.tree.n(at).parent;
        }
        child.map(|child| (child, guarded))
    }

    pub(super) fn swaps_children(&self, container: u32) -> bool {
        matches!(self.watched.get(&container), Some(Watched::Children { .. }))
    }

    pub(super) fn part_swap(&self, container: u32, swap: usize, first: usize, commands: &[super::Command], into: &mut Swaps) {
        if !self.swaps_children(container) {
            return;
        }
        let [x, y] = into.table.get(swap).map_or([0.; 2], |swap| [swap.shell.frame.x - swap.base[0], swap.shell.frame.y - swap.base[1]]);
        let mut last = [None::<(usize, u32)>; 2];
        for (at, command) in commands.iter().enumerate().skip(first) {
            let owner = self.swapped_owner(command.element, container);
            for hidden in [false, true] {
                let Some((child, _)) = owner.filter(|&(_, guarded)| guarded || !hidden) else {
                    last[usize::from(hidden)] = None;
                    continue;
                };
                if let Some((index, _)) = last[usize::from(hidden)].filter(|&(_, known)| known == child) {
                    into.parts[index].range.count += 1;
                    continue;
                }
                if into.parts.len() >= LIMIT {
                    return;
                }
                let layer = self.layer(child, self.layout.tree.n(child).frame);
                let shown = self.movers.shown(child).map_or(layer, |shown| shown.frame);
                last[usize::from(hidden)] = Some((into.parts.len(), child));
                into.parts.push(SwapPart {
                    swap: swap as u32,
                    id: self.identity(child).0,
                    range: TableRange { start: at as u32, count: 1 },
                    guarded: hidden,
                    place: [x + layer.x, y + layer.y],
                    shown: [x + shown.x, y + shown.y],
                    fade: self.entrances.fade_in(child),
                });
            }
        }
    }

    pub(crate) fn watch(&mut self, element: u32, next: Option<Watched>) {
        match next {
            Some(next) => {
                if self.watched.get(&element) != Some(&next) {
                    self.watched.insert(element, next);
                    self.layout.tree.forget_reach(element);
                }
            }
            None if self.watched.is_empty() => {}
            None => {
                self.watched.remove(&element);
            }
        }
    }

    fn swapped_children(&self, element: u32, into: &mut Vec<InstanceId>) {
        let tree = &self.layout.tree;
        for &child in tree.children(element) {
            if tree.is_lazy(child) {
                continue;
            }
            if tree.n(child).kind.transparent() {
                self.swapped_children(child, into);
            } else {
                into.push(self.identity(child));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(text: &str) -> Watched {
        Watched::Text {
            style: "pushNumeric".into(),
            text: text.into(),
        }
    }

    fn track(shown: Watched) -> Track {
        Track {
            drawn: true,
            shown,
            children: vec![],
            turn: 0,
            active: None,
            place: (0, [0.; 2]),
            outside: false,
        }
    }

    #[test]
    fn text_directions_durations_and_reduced_motion_follow_the_document() {
        for (name, movement) in [
            ("fade", SwapMove::Fade),
            ("textMorph", SwapMove::Fade),
            ("fadeWithDefaultTiming", SwapMove::Fade),
            ("numeric", SwapMove::Fade),
            ("push", SwapMove::Push(Edge::Bottom)),
            ("pushDown", SwapMove::Push(Edge::Bottom)),
            ("pushUp", SwapMove::Push(Edge::Top)),
        ] {
            for reduced in [false, true] {
                let swap = Transition::text(name, "3", "12", reduced).unwrap();
                assert_eq!((swap.movement, swap.duration, swap.eases_out), (movement, 0.22, true));
            }
        }
        for (name, movement, duration) in [
            ("stream", SwapMove::Fade, 0.14),
            ("pushNumeric", SwapMove::Push(Edge::Bottom), 0.2),
        ] {
            assert_eq!(Transition::text(name, "3", "12", false), Some(Transition::new(movement, duration)));
            assert_eq!(Transition::text(name, "3", "12", true), None);
        }
        assert_eq!(Transition::text("", "3", "12", false), None);
        assert_eq!(Transition::text("push", "same", "same", false), None);
    }

    #[test]
    fn numeric_pushes_read_signs_after_direction_marks() {
        let movement = |a: &str, b: &str| Transition::text("pushNumeric", a, b, false).map(|t| t.movement);
        let up = Some(SwapMove::Push(Edge::Bottom));
        let down = Some(SwapMove::Push(Edge::Top));
        assert_eq!(movement("1,000", "999"), down);
        assert_eq!(movement("-3", "\u{2212}4"), down);
        assert_eq!(movement("one", "two"), None);
        assert_eq!(movement("05", "5"), None);
        for mark in ['\u{200e}', '\u{200f}', '\u{61c}'] {
            let marked = |s| format!("{mark}{s}");
            assert_eq!(movement(&marked("-6"), &marked("-5")), up);
            assert_eq!(movement(&marked("-5"), &marked("-6")), down);
            assert_eq!(movement(&marked("\u{2212}\u{6f5}"), "\u{6f1}"), up);
            assert_eq!(movement(&marked("-3"), "3"), up);
            assert_eq!(movement("3", &marked("-3")), down);
            assert_eq!(movement(&marked("5"), &marked("6")), up);
        }
    }

    #[test]
    fn a_container_tracks_the_reading_direction_and_the_view_duration() {
        for rtl in [true, false] {
            let movement = |name| Transition::container(name, 0., rtl).movement;
            assert_eq!(movement("pushFromLeft"), SwapMove::Push(if rtl { Edge::Right } else { Edge::Left }));
            assert_eq!(movement("pushFromRight"), SwapMove::Push(if rtl { Edge::Left } else { Edge::Right }));
            assert_eq!(movement("moveInFromTop"), SwapMove::MoveIn(Edge::Bottom));
            assert_eq!(movement("fade"), SwapMove::Fade);
            assert_eq!(movement("flipOrFade"), SwapMove::Fade);
        }
        assert_eq!(Transition::container("fade", 0., false), Transition::new(SwapMove::Fade, 0.18));
        assert_eq!(Transition::container("fade", 0.4, false).duration, 0.4);
        assert_eq!(Transition::container("flipOrFade", 0.4, false).duration, 0.2);
        assert!(!Transition::container("fadeWithDefaultTiming", 0., false).eases_out);
    }

    #[test]
    fn pushes_move_both_pictures_while_move_in_overlays_the_old_one() {
        let size = [40., 20.5];
        for (edge, x, y, way) in [
            (Edge::Left, -1., 0., size[0]),
            (Edge::Right, 1., 0., size[0]),
            (Edge::Top, 0., -1., size[1]),
            (Edge::Bottom, 0., 1., size[1]),
        ] {
            for (progress, old, new) in [(0., 1., 0.), (0.25, 1., 0.5), (0.5, 1., 1.), (0.75, 0.5, 1.), (1., 0., 1.)] {
                let push = SwapMove::Push(edge).poses(progress, size);
                let over = SwapMove::MoveIn(edge).poses(progress, size);
                let gone = (way * progress).round();
                let left = way - gone;
                assert_eq!(push[0], SwapPose { offset: [-gone * x, -gone * y], opacity: old });
                assert_eq!(push[1], SwapPose { offset: [left * x, left * y], opacity: new });
                assert_eq!(over[0], SwapPose { offset: [0.; 2], opacity: old });
                assert_eq!(over[1], push[1]);
            }
        }
        for progress in [0., 0.25, 1.] {
            let [old, new] = SwapMove::Fade.poses(progress, size);
            assert_eq!(old, SwapPose { offset: [0.; 2], opacity: 1. - progress });
            assert_eq!(new, SwapPose { offset: [0.; 2], opacity: progress });
        }
    }

    #[test]
    fn swaps_match_the_core_animation_samples() {
        let size = [30., 20.];
        let text = |name| Transition::text(name, "1", "2", false).unwrap();
        let page = |name| Transition::container(name, 0., false);
        for (share, dx, dy) in [(0.1, 5., 3.), (0.3, 13., 9.), (0.45, 19., 13.), (0.8, 28., 19.)] {
            let eased = Curve::named("easeOut", 1., 0.).progress(share);
            for (swap, x, y) in [
                (text("fade"), 0., 0.),
                (text("push"), 0., 1.),
                (text("pushUp"), 0., -1.),
                (page("fadeWithDefaultTiming"), 0., 0.),
                (page("pushFromLeft"), -1., 0.),
                (page("pushFromRight"), 1., 0.),
                (page("moveInFromTop"), 0., 1.),
            ] {
                let progress = swap.progress(share * swap.duration);
                let [old, new] = swap.movement.poses(progress, size);
                let expected = if swap.eases_out { eased } else { share };
                assert!((progress - expected).abs() < 1e-9);
                assert_eq!(new.offset, [x * (30. - dx), y * (20. - dy)]);
                let leaves = !matches!(swap.movement, SwapMove::MoveIn(_));
                assert_eq!(old.offset, if leaves { [-x * dx, -y * dy] } else { [0.; 2] });
                let factor = if swap.movement == SwapMove::Fade { 1. } else { 2. };
                assert_eq!(old.opacity, (factor * (1. - progress)).min(1.));
                assert_eq!(new.opacity, (factor * progress).min(1.));
            }
        }
    }

    #[test]
    fn numbers_push_towards_the_larger_one() {
        let up = Transition::text("pushNumeric", "9", "10", false).unwrap();
        assert_eq!(up.movement, SwapMove::Push(Edge::Bottom));
        let down = Transition::text("pushNumeric", "3", "\u{200e}\u{2212}3", false).unwrap();
        assert_eq!(down.movement, SwapMove::Push(Edge::Top));
        let arabic = Transition::text("pushNumeric", "٩", "١٠ views", false).unwrap();
        assert_eq!(arabic.movement, SwapMove::Push(Edge::Bottom));
        assert_eq!(Transition::text("pushNumeric", "Edit", "3", false), None);
        assert_eq!(Transition::text("pushNumeric", "2", "3", true), None);
        assert_eq!(Transition::text("push", "a", "a", false), None);
        assert_eq!(Transition::text("opacity", "a", "b", true).unwrap().duration, 0.22);
    }

    #[test]
    fn containers_mirror_their_edge_and_keep_their_own_duration() {
        let left = Transition::container("pushFromLeft", 0., false);
        assert_eq!((left.movement, left.duration), (SwapMove::Push(Edge::Left), 0.18));
        let mirrored = Transition::container("pushFromLeft", 0.3, true);
        assert_eq!((mirrored.movement, mirrored.duration), (SwapMove::Push(Edge::Right), 0.3));
        assert!(!Transition::container("fadeWithDefaultTiming", 0., false).eases_out);
    }

    #[test]
    fn poses_move_by_whole_points() {
        let [old, new] = SwapMove::Push(Edge::Bottom).poses(0.25, [40., 21.]);
        assert_eq!((old.offset, old.opacity), ([0., -5.], 1.));
        assert_eq!((new.offset, new.opacity), ([0., 16.], 0.5));
        let [old, new] = SwapMove::MoveIn(Edge::Left).poses(0.75, [40., 21.]);
        assert_eq!((old.offset, old.opacity), ([0., 0.], 0.5));
        assert_eq!((new.offset, new.opacity), ([-10., 0.], 1.));
    }

    #[test]
    fn a_text_push_eases_out_and_ends_after_220_milliseconds() {
        let next = Watched::Text { style: "push".into(), text: "12".into() };
        let mut shown = track(Watched::Text { style: "push".into(), text: "3".into() });
        shown.update(&next, vec![], false, Stage::at(5.));
        let (push, start) = shown.active.unwrap();
        assert_eq!((start, push.duration), (5., 0.22));
        assert_eq!(push.movement, SwapMove::Push(Edge::Bottom));
        assert_eq!([push.progress(0.), push.progress(0.22)], [0., 1.]);
        let middle = Curve::named("easeOut", 0.22, 0.).progress(0.11);
        assert!((push.progress(5.11 - start) - middle).abs() < 1e-9);
        for (now, running) in [(5.21, true), (5.22, false), (5.23, false)] {
            shown.update(&next, vec![], false, Stage::at(now));
            assert_eq!(shown.active.is_some(), running, "at {now}");
        }
    }

    #[test]
    fn a_swap_ends_with_its_time_and_starts_again_from_the_next_text() {
        let mut shown = track(text("1"));
        shown.update(&text("2"), vec![], false, Stage::at(0.));
        assert_eq!(shown.turn, 1);
        shown.update(&text("2"), vec![], false, Stage::at(0.19));
        assert!(shown.active.is_some());
        shown.update(&text("2"), vec![], false, Stage::at(0.2));
        assert!(shown.active.is_none());
        shown.update(&text("3"), vec![], false, Stage::at(5.));
        assert!(shown.active.is_some_and(|(_, start)| start == 5.));
        assert_eq!(shown.turn, 2);
    }

    #[test]
    fn only_a_child_that_leaves_swaps_the_children() {
        let children = |ids: &[u64]| ids.iter().map(|&id| InstanceId(id)).collect::<Vec<_>>();
        let style = Watched::Children {
            style: "fade".into(),
            animation: 0.,
        };
        let mut shown = Track {
            children: children(&[1]),
            ..track(style.clone())
        };
        shown.update(&style, children(&[1, 2]), false, Stage::at(0.));
        assert!(shown.active.is_none());
        shown.update(&style, children(&[3]), false, Stage::at(1.));
        assert!(shown.active.is_some());
        let calm = Stage {
            reduces_motion: true,
            ..Stage::at(1.1)
        };
        shown.update(&style, children(&[3]), false, calm);
        assert!(shown.active.is_none());
    }
    #[test]
    fn interrupted_optional_flip_fades_while_a_forced_flip_restarts() {
        for (name, second) in [("flip", SwapMove::Flip), ("flipOrFade", SwapMove::Fade)] {
            let style = Watched::Children {
                style: name.into(),
                animation: 0.,
            };
            let mut swap = Track {
                children: vec![InstanceId(1)],
                ..track(style.clone())
            };
            swap.update(&style, vec![InstanceId(2)], false, Stage::at(0.));
            let (first, _) = swap.active.unwrap();
            assert_eq!((first.movement, first.duration), (SwapMove::Flip, 0.4));
            swap.update(&style, vec![InstanceId(3)], false, Stage::at(0.1));
            assert_eq!(swap.active.unwrap().0.movement, second);
            swap.update(&style, vec![InstanceId(3)], false, Stage::at(0.6));
            assert!(swap.active.is_none());
        }
    }
}
