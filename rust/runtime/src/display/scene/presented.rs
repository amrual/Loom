use super::*;

struct Place {
    turn: Affine,
    origin: [f64; 2],
    clip: Frame,
    opacity: f64,
}

struct Turned {
    next: usize,
    all: Affine,
}

fn turned(scene: &Scene) -> Map<u32, Turned> {
    let mut found = Map::<u32, Turned>::default();
    let mut open = Vec::<(usize, Affine)>::new();
    for (at, command) in scene.commands.iter().enumerate() {
        while open.last().is_some_and(|&(end, _)| end <= at) {
            open.pop();
        }
        let around = open.last().map_or(Shift::NONE.t, |&(_, turn)| turn);
        let own = found.entry(command.element).or_insert(Turned { next: at, all: around });
        if let Step::Group { effect, end } = command.step {
            let all = scene.flat_turn(effect).map_or(around, |turn| turn.then(around));
            open.push((end as usize, all));
            if own.next == at {
                *own = Turned { next: at + 1, all };
            }
        }
    }
    found
}

impl PageLayout {
    pub fn presented(&self, scene: &Scene, viewport: Size, mut visit: impl FnMut(u32, Frame, f64)) {
        let clip = Frame { width: viewport.width, height: viewport.height, ..Frame::default() };
        let place = Place { turn: Shift::NONE.t, origin: [0.; 2], clip, opacity: 1. };
        self.visit_presented(self.root(), &place, &turned(scene), 0, &mut visit);
    }

    fn visit_presented(&self, e: u32, place: &Place, turned: &Map<u32, Turned>, depth: usize, visit: &mut impl FnMut(u32, Frame, f64)) {
        let tree = &self.layout.tree;
        if depth >= MAX_DEPTH || e == NIL || tree.style(e).has(flag::HIDDEN) || self.paints[e as usize].masks {
            return;
        }
        let node = tree.n(e);
        let mut inside = Place { ..*place };
        if !node.kind.transparent() {
            let layer = self.layer(e, node.frame);
            let shown = self.movers.shown(e);
            let local = shown.map_or(layer, |shown| shown.frame);
            let entrance = self.entrances.pose(e).map_or(1., |pose| pose.opacity);
            inside.opacity *= shown.map_or(self.paints[e as usize].opacity, |shown| shown.opacity) * entrance;
            let arrival = self.matching.arriving_frame(e);
            let frame = arrival.unwrap_or(Frame {
                x: place.origin[0] + local.x,
                y: place.origin[1] + local.y,
                ..local
            });
            inside.turn = turned.get(&e).map_or_else(
                || self.turned(e, shown.map_or_else(|| self.turn(e), |shown| shown.turn), frame).then(place.turn),
                |own| own.all,
            );
            let seen = inside.turn.bounds(frame);
            if inside.opacity <= UNSEEN {
                return;
            }
            if touches_margin(seen, place.clip, 0.) {
                visit(e, seen, inside.opacity);
            }
            if self.clips_children(e, node.kind) {
                inside.clip = crossing(seen, place.clip);
            }
            let (offset, slide) = (tree.offset(e), self.movers.updates.slide(e));
            inside.origin = [
                frame.x + node.frame.x - layer.x - offset.x - slide[0] + self.grown_before_content(e, shown.filter(|_| arrival.is_none()).map(|s| s.frame)),
                frame.y + node.frame.y - layer.y - offset.y - slide[1],
            ];
        }
        let chosen = (node.kind == Kind::Fits).then(|| tree.chosen(e));
        for &child in tree.children(e) {
            if chosen.is_none_or(|chosen| self.holds(child, chosen)) {
                self.visit_presented(child, &inside, turned, depth + 1, visit);
            }
        }
    }
}
