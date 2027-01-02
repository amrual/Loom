use super::Point;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    Horizontal,
    Vertical,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Move {
    pub axis: Axis,
    pub distance: f64,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct WheelAxis {
    pub axis: Option<Axis>,
    travel: Point,
    held: Point,
}

impl WheelAxis {
    #[inline]
    pub fn advance(&mut self, dx: f64, dy: f64, ended: bool) -> Option<Move> {
        let dx = if dx.is_finite() { dx } else { 0. };
        let dy = if dy.is_finite() { dy } else { 0. };
        if let Some(axis) = self.axis {
            return Some(Move {
                axis,
                distance: if axis == Axis::Horizontal { dx } else { dy },
            });
        }
        self.travel.x += dx.abs();
        self.travel.y += dy.abs();
        self.held.x += dx;
        self.held.y += dy;
        let travel = if self.travel.y >= self.travel.x {
            self.travel.y
        } else {
            self.travel.x
        };
        if !(travel >= 4.0 || ended) {
            return None;
        }
        let movement = if self.travel.x > self.travel.y {
            Move {
                axis: Axis::Horizontal,
                distance: self.held.x,
            }
        } else {
            Move {
                axis: Axis::Vertical,
                distance: self.held.y,
            }
        };
        self.axis = Some(movement.axis);
        Some(movement)
    }
}

#[cfg(test)]
mod tests {
    use super::{Axis::*, *};

    #[test]
    fn resolution_is_lazy_and_lost_momentum_is_swallowed() {
        use Phase::{Began, Changed, Ended, MayBegin};
        use ScrollOutcome::{Deliver, Pass, Swallow};
        let mut route = ScrollRoute::default();
        assert_eq!(route.route(MayBegin, Phase::None, || unreachable!()), Pass);
        assert!(route.needs_hit(Began, Phase::None));
        assert_eq!(route.route(Began, Phase::None, || Some(3)), Deliver { instance: 3, phase: Began, momentum: Phase::None });
        assert_eq!(route.bindings(), (Some(3), true, None, false));
        assert_eq!(route.route(Ended, Phase::None, || unreachable!()), Deliver { instance: 3, phase: Ended, momentum: Phase::None });
        assert_eq!(route.bindings(), (None, false, Some(3), true));
        assert_eq!(route.route(Phase::None, Changed, || unreachable!()), Deliver { instance: 3, phase: Phase::None, momentum: Changed });
        route.forget(3);
        for phase in [Began, Changed, Ended] {
            assert_eq!(route.route(Phase::None, phase, || unreachable!()), Swallow);
        }
        assert_eq!(route.bindings(), (None, false, None, false));
        assert_eq!(route.route(Phase::None, Changed, || unreachable!()), Pass);
    }

    #[test]
    fn cancellation_and_a_new_gesture_both_drop_the_momentum_owner() {
        use Phase::{Began, Cancelled, Changed, Ended};
        let mut route = ScrollRoute::default();
        route.route(Began, Phase::None, || Some(1));
        assert_eq!(route.cancel(), Some(1));
        assert_eq!(route.cancel(), None);
        assert_eq!(route.bindings(), (None, false, None, false));
        route.route(Began, Phase::None, || Some(1));
        route.route(Cancelled, Phase::None, || unreachable!());
        assert_eq!(route.route(Phase::None, Began, || unreachable!()), ScrollOutcome::Pass);
        route.route(Began, Phase::None, || Some(1));
        route.route(Ended, Phase::None, || unreachable!());
        route.route(Began, Phase::None, || Some(2));
        assert_eq!(route.route(Phase::None, Changed, || unreachable!()), ScrollOutcome::Pass);
        assert_eq!(route.bindings(), (Some(2), true, None, false));
    }

    #[test]
    fn waits_for_four_points_and_delivers_whole_distance() {
        let mut wheel = WheelAxis::default();
        assert_eq!(wheel.advance(-2., 1., false), None);
        assert_eq!(wheel.advance(-1.5, 0., false), None);
        assert_eq!(
            wheel.advance(-0.5, 0., false),
            Some(Move {
                axis: Horizontal,
                distance: -4.
            })
        );
        assert_eq!(
            wheel.advance(1., -80., false),
            Some(Move {
                axis: Horizontal,
                distance: 1.
            })
        );
    }

    #[test]
    fn travel_counts_both_ways_and_ties_are_vertical() {
        let mut wheel = WheelAxis::default();
        assert_eq!(wheel.advance(3., 0., false), None);
        assert_eq!(
            wheel.advance(-3., 5., false),
            Some(Move {
                axis: Horizontal,
                distance: 0.
            })
        );
        assert_eq!(
            WheelAxis::default().advance(9., -9., false),
            Some(Move {
                axis: Vertical,
                distance: -9.
            })
        );
    }

    #[test]
    fn end_decides_short_gesture() {
        let mut wheel = WheelAxis::default();
        assert_eq!(wheel.advance(1., 0., false), None);
        assert_eq!(
            wheel.advance(1., 0., true),
            Some(Move {
                axis: Horizontal,
                distance: 2.
            })
        );
        assert_eq!(
            WheelAxis::default().advance(0., 0., true).unwrap().axis,
            Vertical
        );
    }

    #[test]
    fn non_finite_deltas_do_not_poison_wheel_axis() {
        let mut wheel = WheelAxis::default();
        assert_eq!(wheel.advance(f64::NAN, 0., false), None);
        assert_eq!(
            wheel.advance(0., 10., false),
            Some(Move {
                axis: Vertical,
                distance: 10.
            })
        );
        assert_eq!(
            wheel.advance(f64::NAN, -2., false),
            Some(Move {
                axis: Vertical,
                distance: -2.
            })
        );
        assert_eq!(
            wheel.advance(0., f64::NAN, false),
            Some(Move {
                axis: Vertical,
                distance: 0.
            })
        );

        let mut horizontal = WheelAxis::default();
        assert_eq!(horizontal.advance(3., 0., false), None);
        assert_eq!(horizontal.advance(f64::NAN, f64::NAN, false), None);
        assert_eq!(
            horizontal.advance(2., 0., false),
            Some(Move {
                axis: Horizontal,
                distance: 5.
            })
        );
        assert_eq!(
            horizontal.advance(f64::INFINITY, 0., false),
            Some(Move {
                axis: Horizontal,
                distance: 0.
            })
        );

        let mut infinite = WheelAxis::default();
        assert_eq!(infinite.advance(f64::INFINITY, 0., false), None);
        assert_eq!(
            infinite.advance(0., 6., false),
            Some(Move {
                axis: Vertical,
                distance: 6.
            })
        );

        assert_eq!(
            WheelAxis::default().advance(f64::NAN, f64::NEG_INFINITY, true),
            Some(Move {
                axis: Vertical,
                distance: 0.
            })
        );
        assert_eq!(
            WheelAxis::default().advance(f64::NAN, 5., false),
            Some(Move {
                axis: Vertical,
                distance: 5.
            })
        );
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    None,
    MayBegin,
    Began,
    Changed,
    Ended,
    Cancelled,
}

impl Phase {
    pub fn from_flags(flags: u64) -> Self {
        match flags {
            0 => Self::None,
            1 => Self::Began,
            8 => Self::Ended,
            16 => Self::Cancelled,
            32 => Self::MayBegin,
            _ => Self::Changed,
        }
    }

    pub fn flags(self) -> super::swipe_wheel::EventPhase {
        super::swipe_wheel::EventPhase(match self {
            Self::None => 0,
            Self::MayBegin => 32,
            Self::Began => 1,
            Self::Changed => 4,
            Self::Ended => 8,
            Self::Cancelled => 16,
        })
    }

    fn ends(self) -> bool {
        matches!(self, Self::Ended | Self::Cancelled)
    }

    fn delivered(self) -> Self {
        if self == Self::MayBegin {
            Self::Changed
        } else {
            self
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScrollOutcome {
    Pass,
    Swallow,
    Deliver {
        instance: u32,
        phase: Phase,
        momentum: Phase,
    },
}

#[derive(Clone, Copy, Default, Debug)]
pub struct ScrollRoute {
    target: Option<u32>,
    resolved: bool,
    momentum_target: Option<u32>,
    claims_momentum: bool,
}

impl ScrollRoute {
    pub fn bindings(self) -> (Option<u32>, bool, Option<u32>, bool) {
        (self.target, self.resolved, self.momentum_target, self.claims_momentum)
    }

    fn needs_hit(self, phase: Phase, momentum: Phase) -> bool {
        momentum == Phase::None && (phase == Phase::None ||
            (phase != Phase::MayBegin && !phase.ends() && (phase == Phase::Began || !self.resolved)))
    }

    pub fn forget(&mut self, instance: u32) {
        if self.target == Some(instance) {
            self.target = None;
        }
        if self.momentum_target == Some(instance) {
            self.momentum_target = None;
        }
    }

    pub fn cancel(&mut self) -> Option<u32> {
        std::mem::take(self).target
    }

    pub fn route(
        &mut self,
        phase: Phase,
        momentum: Phase,
        hit: impl FnOnce() -> Option<u32>,
    ) -> ScrollOutcome {
        if momentum != Phase::None {
            if !self.claims_momentum {
                return ScrollOutcome::Pass;
            }
            let target = self.momentum_target;
            if momentum.ends() {
                self.claims_momentum = false;
                self.momentum_target = None;
            }
            return target.map_or(ScrollOutcome::Swallow, |instance| ScrollOutcome::Deliver {
                instance,
                phase: Phase::None,
                momentum: momentum.delivered(),
            });
        }
        if phase == Phase::MayBegin {
            return ScrollOutcome::Pass;
        }
        let target = if phase == Phase::None {
            hit()
        } else {
            if self.needs_hit(phase, momentum) {
                self.resolved = true;
                self.claims_momentum = false;
                self.momentum_target = None;
                self.target = hit();
            }
            let target = self.target;
            if phase.ends() {
                self.target = None;
                self.resolved = false;
                self.claims_momentum = phase == Phase::Ended && target.is_some();
                self.momentum_target = target.filter(|_| self.claims_momentum);
            }
            target
        };
        target.map_or(ScrollOutcome::Pass, |instance| ScrollOutcome::Deliver {
            instance,
            phase,
            momentum: Phase::None,
        })
    }
}

impl ScrollRoute {
    pub(super) fn indices(self) -> (Option<u32>, Option<u32>) {
        (self.target, self.momentum_target)
    }
    pub(super) fn rebind(&mut self, target: Option<u32>, momentum: Option<u32>) {
        self.target = target;
        self.momentum_target = momentum;
    }
}
