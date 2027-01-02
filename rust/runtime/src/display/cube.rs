use super::effects::Fields;
use super::motion::{Paces, Track};
use crate::layout::style::Input;
use crate::model::Frame;
use crate::values::Result;
use loom_motion::transforms::Matrix;
use loom_motion::{Curve, CurveKind, Point, Preset};
use std::collections::HashMap;
use std::f64::consts::FRAC_PI_2;

const SETTLE: f64 = 0.25;
const DEPTH: f64 = -3500.;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cube {
    progress: f64,
    direction: f64,
    settles: bool,
    window: Option<Frame>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Face {
    pub matrix: Option<Matrix>,
    pub opacity: f64,
}

/// A rectangular native view takes a tangent of this root-space plane at `point`.
/// Its own model frame and opt-in ancestor transforms are applied independently.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NativeCubePose {
    pub matrix: Option<Matrix>,
    pub point: [f64; 2],
    pub opacity: f64,
    pub visible: bool,
    pub moving: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Turning {
    turn: f64,
    fade: f64,
}

struct Motion {
    turn: Track<f64>,
    fade: Track<f64>,
    target: f64,
    shown: Turning,
    drawn: bool,
}

#[derive(Default)]
pub(crate) struct Cubes {
    motions: HashMap<u32, Motion>,
}

impl Cube {
    pub(super) fn read(fields: &Fields<'_>) -> Result<Self> {
        let progress = fields.input("progress")?.double().filter(|v| !v.is_nan()).unwrap_or(0.);
        let window = match fields.list("box")? {
            Some(&[x, y, width, height]) => {
                let side = |value| fields.values.double(value);
                match (side(x), side(y), side(width), side(height)) {
                    (Some(x), Some(y), Some(width), Some(height)) if width > 0. && height > 0. => Some(Frame { x, y, width, height }),
                    _ => None,
                }
            }
            _ => None,
        };
        Ok(Self {
            progress: progress.clamp(0., 1.),
            direction: if matches!(fields.input("direction")?, Input::Text("left")) { -1. } else { 1. },
            settles: fields.input("settle")?.truthy(),
            window,
        })
    }

    pub(super) fn rest(&self, index: usize, frame: Frame, offset: [f64; 2], container: [f64; 2]) -> Option<Face> {
        self.face(index, Turning { turn: self.progress, fade: self.progress }, frame, offset, container)
    }

    fn settles_from(&self, previous: f64) -> bool {
        self.settles && previous != self.progress && (self.progress == 0. || self.progress == 1.)
    }

    fn placed(&self, index: usize, turn: f64, frame: Frame, container: [f64; 2]) -> Matrix {
        let side = self.window.unwrap_or(frame);
        let whole = self.window.unwrap_or(Frame { x: 0., y: 0., width: container[0], height: container[1] });
        let hinge = side.width / 2.;
        let opened = match index {
            0 => Matrix::IDENTITY,
            _ if self.direction > 0. => Matrix::IDENTITY.translated(-side.width, 0., 0.).rotated(-FRAC_PI_2, [0., 1., 0.]),
            _ => Matrix::IDENTITY.rotated(FRAC_PI_2, [0., 1., 0.]).translated(side.width, 0., 0.),
        };
        let opened = match index {
            0 => opened,
            _ => about(opened, [hinge, 0.]),
        };
        let half = whole.width / 2.;
        let mut perspective = Matrix::IDENTITY;
        perspective.0[11] = 1. / DEPTH;
        let turned = Matrix::rotation(self.direction * FRAC_PI_2 * turn, [0., 1., 0.])
            .concat(Matrix::IDENTITY.translated(self.direction * half * turn, 0., -half * turn))
            .concat(perspective);
        about(opened, middle(side)).concat(about(turned, middle(whole)))
    }

    fn face(&self, index: usize, at: Turning, frame: Frame, offset: [f64; 2], container: [f64; 2]) -> Option<Face> {
        let opacity = face_opacity(index, at.fade);
        let moved = Frame { x: frame.x + offset[0], y: frame.y + offset[1], ..frame };
        let ([x, y], [left, top]) = (middle(moved), middle(frame));
        let matrix = Matrix::IDENTITY
            .translated(x, y, 0.)
            .concat(self.placed(index, at.turn, moved, container))
            .concat(Matrix::IDENTITY.translated(-left, -top, 0.));
        let flat = matrix.flattened(Point::default()).0;
        let area = flat[0] * flat[3] - flat[1] * flat[2];
        if opacity <= 0. || area.is_nan() || area <= 1e-12 {
            return None;
        }
        Some(Face { matrix: moved_plane(matrix, flat), opacity })
    }
}

fn moved_plane(matrix: Matrix, flat: [f64; 6]) -> Option<Matrix> {
    let rests = matrix.0[3] == 0. && matrix.0[7] == 0. && flat == [1., 0., 0., 1., 0., 0.];
    (!rests).then_some(matrix)
}

fn face_opacity(index: usize, fade: f64) -> f64 {
    f64::from((if index == 0 { 1. - fade } else { fade }) as f32)
}

fn middle(frame: Frame) -> [f64; 2] {
    [frame.x + frame.width / 2., frame.y + frame.height / 2.]
}

fn about(matrix: Matrix, [x, y]: [f64; 2]) -> Matrix {
    Matrix::IDENTITY.translated(-x, -y, 0.).concat(matrix).concat(Matrix::IDENTITY.translated(x, y, 0.))
}

impl Cubes {
    pub fn begin(&mut self) {
        self.motions.retain(|_, motion| std::mem::take(&mut motion.drawn));
    }

    pub fn forget(&mut self, container: u32) {
        if !self.motions.is_empty() {
            self.motions.remove(&container);
        }
    }

    pub fn follow(&mut self, container: u32, cube: &Cube, now: f64, reduces_motion: bool) -> bool {
        let progress = cube.progress;
        let motion = self.motions.entry(container).or_insert_with(|| Motion {
            turn: Track::new(progress),
            fade: Track::new(progress),
            target: progress,
            shown: Turning { turn: progress, fade: progress },
            drawn: true,
        });
        motion.drawn = true;
        let settles = !reduces_motion && cube.settles_from(motion.target);
        if (reduces_motion || !cube.settles) && motion.turn.runs() {
            (motion.turn, motion.fade) = (Track::new(progress), Track::new(progress));
        }
        motion.target = progress;
        let pace = |preset| Paces::of(settles.then(|| Curve::new(CurveKind::Preset(preset), SETTLE, 0.)), now);
        motion.shown = Turning {
            turn: motion.turn.aim(progress, pace(Preset::EaseInOut), false, now),
            fade: motion.fade.aim(progress, pace(Preset::EaseOut), false, now),
        };
        motion.turn.runs()
    }

    pub(crate) fn native(&mut self, container: u32, cube: &Cube, side: usize, bounds: Frame, content: Frame, now: f64, reduced: bool) -> NativeCubePose {
        // A placement-only page can receive a new target before it has drawn a frame.
        // Aim the very same tracks the drawer uses; a second read at this time is inert.
        let moving = self.follow(container, cube, now, reduced);
        let shown = self.motions[&container].shown;
        let local = Frame { x: content.x - bounds.x, y: content.y - bounds.y, ..content };
        let center = middle(cube.window.unwrap_or(local));
        let point = [center[0] + bounds.x, center[1] + bounds.y];
        let matrix = about(cube.placed(side, shown.turn, local, [bounds.width, bounds.height]), [bounds.x, bounds.y]);
        let flat = matrix.flattened(Point { x: point[0], y: point[1] }).0;
        let opacity = face_opacity(side, shown.fade);
        let visible = opacity > 0. && flat[0] * flat[3] - flat[1] * flat[2] > 1e-12;
        NativeCubePose { point, opacity, visible, moving, matrix: moved_plane(matrix, flat) }
    }

    pub(super) fn face(&self, container: u32, cube: &Cube, index: usize, frame: Frame, offset: [f64; 2], size: [f64; 2]) -> Option<Face> {
        match self.motions.get(&container) {
            Some(motion) => cube.face(index, motion.shown, frame, offset, size),
            None => cube.rest(index, frame, offset, size),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: Frame = Frame { x: 0., y: 0., width: 200., height: 80. };

    fn cube(progress: f64, direction: f64) -> Cube {
        Cube { progress, direction, settles: false, window: None }
    }

    fn shown(cube: Cube, index: usize) -> Option<Face> {
        Cubes::default().face(1, &cube, index, FRAME, [0.; 2], [FRAME.width, FRAME.height])
    }

    fn place(face: Face, x: f64, y: f64) -> [f64; 2] {
        let m = face.matrix.unwrap_or(Matrix::IDENTITY).0;
        let (x, y) = (x - 100., y - 40.);
        let w = m[3] * x + m[7] * y + m[15];
        [(m[0] * x + m[4] * y + m[12]) / w, (m[1] * x + m[5] * y + m[13]) / w]
    }

    #[test]
    fn the_shown_side_lies_flat_at_both_ends_and_the_other_is_gone() {
        for direction in [-1., 1.] {
            for index in 0..2 {
                let ends = shown(cube(index as f64, direction), index).unwrap();
                assert_eq!(ends.opacity, 1.);
                let [x, y] = place(ends, 0., 80.);
                assert!((x + 100.).abs() < 1e-6 && (y - 40.).abs() < 1e-6);
                assert!(shown(cube(index as f64, direction), 1 - index).is_none());
            }
        }
        assert_eq!(shown(cube(0., 1.), 0).unwrap().matrix, None);
    }

    #[test]
    fn a_side_turned_away_is_gone_before_it_is_transparent() {
        for direction in [-1., 1.] {
            assert!(shown(cube(0.01, direction), 0).is_some());
            assert!(shown(cube(0.01, direction), 1).is_none());
            assert!(shown(cube(0.99, direction), 0).is_none());
            assert!(shown(cube(0.99, direction), 1).is_some());
        }
    }

    #[test]
    fn both_sides_meet_at_one_edge() {
        for (direction, first, second) in [(1., 0., 200.), (-1., 200., 0.)] {
            let sides = [0, 1].map(|index| shown(cube(0.5, direction), index).unwrap());
            for y in [0., 80.] {
                let [a, b] = [place(sides[0], first, y), place(sides[1], second, y)];
                assert!((a[0] - b[0]).abs() < 1e-6 && (a[1] - b[1]).abs() < 1e-6);
            }
        }
    }

    #[test]
    fn a_settling_cube_turns_for_a_quarter_of_a_second_and_a_dragged_one_follows() {
        let mut cubes = Cubes::default();
        let at = |cubes: &Cubes| cubes.motions[&1].shown;
        let settling = |progress| Cube { settles: true, ..cube(progress, 1.) };
        assert!(!cubes.follow(1, &cube(0.4, 1.), 1., false));
        assert!(cubes.follow(1, &settling(1.), 2., false));
        assert_eq!(at(&cubes), Turning { turn: 0.4, fade: 0.4 });
        assert!(cubes.follow(1, &settling(1.), 2.125, false));
        assert!((at(&cubes).turn - 0.7).abs() < 1e-6 && at(&cubes).fade > 0.7);
        assert!(!cubes.follow(1, &settling(1.), 2.25, false));
        assert_eq!(at(&cubes), Turning { turn: 1., fade: 1. });
        assert!(cubes.follow(1, &settling(0.), 3., false));
        assert!(!cubes.follow(1, &cube(0.2, 1.), 3.1, false));
        assert_eq!(at(&cubes), Turning { turn: 0.2, fade: 0.2 });
        cubes.begin();
        cubes.begin();
        assert!(cubes.motions.is_empty());
    }
}
