use crate::pages::{Page, PageMetrics, ScreenNavigation, StageGeometry, Staging, Turn};
use std::collections::VecDeque;

mod presentation;
pub use presentation::{Layer, ScreenStack};

/// A page that left is taken out when its transition ends and asks with its turn. A forgotten turn keeps the
/// page, so there has to be room for every page that can be shown before the first transition ends.
const REMEMBERED_TURNS: usize = 4096;

#[repr(u8)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Style {
    Push,
    Pop,
    #[default]
    None,
}

impl From<u8> for Style {
    fn from(value: u8) -> Self {
        match value {
            0 => Self::Push,
            1 => Self::Pop,
            _ => Self::None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Push {
    pub requested: Option<Style>,
    pub animated: bool,
    pub clears: bool,
    pub shows_default: bool,
    pub immediate: bool,
    pub always: bool,
    pub primary: bool,
    pub main: bool,
}

#[derive(Clone, Copy, Debug)]
pub enum Command {
    Insert(u64, isize),
    Drop(u64),
    Lock(bool),
    Push(u64, u64, Push),
    Back { style: Style, animated: bool, default_empty: u64, main: bool, always: bool, forced: bool },
    Remove { screen: u64, empty: u64, up_next: bool },
    Keep(usize),
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Release {
    #[default]
    Now,
    AfterCommit,
    AfterTransition,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Removed {
    #[default]
    None,
    One(u64),
    Many(Vec<u64>),
}

impl Removed {
    pub fn screens(&self) -> &[u64] {
        match self {
            Self::None => &[],
            Self::One(id) => std::slice::from_ref(id),
            Self::Many(ids) => ids,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Outcome {
    pub removed: Removed,
    pub show: u64,
    pub style: Style,
    pub release: Release,
    pub empty_back: bool,
    pub drop_after: u64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Departure {
    Release,
    Detach,
    Stay,
}

pub struct Stack {
    screens: ScreenNavigation<u64>,
    turns: VecDeque<Turn<u64>>,
    first_turn: u64,
}

impl Stack {
    pub fn new(root: u64) -> Self {
        Self { screens: ScreenNavigation::new(root), turns: VecDeque::new(), first_turn: 1 }
    }

    pub fn screens(&self) -> &[u64] {
        self.screens.screens()
    }

    pub fn displayed(&self) -> u64 {
        self.screens.displayed
    }

    pub fn previous(&self) -> Option<u64> {
        self.screens.previous()
    }

    pub fn locked(&self) -> bool {
        self.screens.locked
    }

    fn release(&self, style: Option<Style>) -> Release {
        match style {
            None => Release::Now,
            Some(Style::None) => Release::AfterCommit,
            Some(_) => Release::AfterTransition,
        }
    }

    fn show(&self, show: u64, style: Style) -> Outcome {
        Outcome { show, style, ..Outcome::default() }
    }

    pub fn to_root(&mut self, empty: u64) -> Outcome {
        if self.screens().first() != Some(&empty) {
            self.screens.insert(empty, 0);
        }
        Outcome {
            removed: Removed::Many(self.screens.truncate(1)),
            release: Release::AfterTransition,
            ..self.show(empty, Style::None)
        }
    }

    pub fn apply(&mut self, command: Command) -> Outcome {
        match command {
            Command::Insert(screen, index) => {
                self.screens.insert(screen, index);
                Outcome::default()
            }
            Command::Drop(screen) => {
                let removed = if self.screens.remove(screen) { Removed::One(screen) } else { Removed::None };
                Outcome { removed, ..Outcome::default() }
            }
            Command::Lock(locked) => {
                self.screens.locked = locked;
                Outcome::default()
            }
            Command::Push(screen, root, push) => {
                let depth = self.screens().len();
                let replaces = push.clears || push.primary;
                let instant = replaces && !push.always && (depth == 2 || (push.main && push.immediate));
                let animate = push.animated && depth > 0 && !(replaces && push.main && push.shows_default) && !instant;
                let style = push.requested.unwrap_or(if animate { Style::Push } else { Style::None });
                let removed = if replaces {
                    Removed::Many(self.screens.replace(screen, root))
                } else {
                    self.screens.insert(screen, isize::MAX);
                    Removed::None
                };
                Outcome { removed, release: self.release(Some(style)), ..self.show(screen, style) }
            }
            Command::Back { style, animated, default_empty, main, always, forced } => {
                let Some(previous) = self.screens.previous() else {
                    return Outcome { empty_back: true, ..Outcome::default() };
                };
                let empty = main && previous == default_empty;
                let style = if forced || always || (animated && !empty) { style } else { Style::None };
                let removed = self.screens.pop().map_or(Removed::None, Removed::One);
                Outcome { removed, ..self.show(previous, style) }
            }
            Command::Remove { screen, empty, up_next } => {
                if screen == empty {
                    return Outcome::default();
                }
                let Some(index) = self.screens().iter().position(|&v| v == screen) else {
                    return Outcome::default();
                };
                let depth = self.screens().len();
                if !up_next || index + 1 != depth {
                    self.screens.remove(screen);
                    Outcome { removed: Removed::One(screen), drop_after: screen, ..Outcome::default() }
                } else if depth < 2 {
                    self.to_root(empty)
                } else {
                    let previous = self.screens()[index - 1];
                    Outcome { drop_after: screen, ..self.show(previous, Style::None) }
                }
            }
            Command::Keep(keep) => {
                let removed = Removed::Many(self.screens.truncate(keep));
                let show = self.screens().last().copied().filter(|&top| top != self.displayed()).unwrap_or(0);
                Outcome { removed, show, ..Outcome::default() }
            }
        }
    }

    pub fn begin(&mut self, screen: u64) -> u64 {
        let turn = self.screens.begin(screen);
        if self.turns.len() == REMEMBERED_TURNS {
            self.turns.pop_front();
            self.first_turn += 1;
        }
        self.turns.push_back(turn);
        self.first_turn + self.turns.len() as u64 - 1
    }

    fn turn(&self, turn: u64) -> Option<Turn<u64>> {
        self.turns.get(usize::try_from(turn.checked_sub(self.first_turn)?).ok()?).copied()
    }

    pub fn commit(&mut self, turn: u64) {
        if let Some(turn) = self.turn(turn) {
            self.screens.show(turn);
        }
    }

    pub fn transition(&mut self, screen: u64) -> u64 {
        let turn = self.begin(screen);
        self.commit(turn);
        turn
    }

    pub fn is_current(&self, turn: u64) -> bool {
        self.turn(turn).is_some_and(|turn| self.screens.is_current(turn))
    }

    pub fn has_left(&self, turn: u64) -> bool {
        self.turn(turn).is_some_and(|turn| self.screens.has_left(turn))
    }

    pub fn unlock(&mut self, turn: u64) {
        if let Some(turn) = self.turn(turn) {
            self.screens.unlock(turn);
        }
    }

    pub fn depart(&self, turn: u64, animated: bool, keeps: bool, previous_keeps: bool) -> Departure {
        let Some(turn) = self.turn(turn) else { return Departure::Stay };
        if !self.screens.has_left(turn) {
            Departure::Stay
        } else if !self.screens().contains(&turn.previous) {
            Departure::Release
        } else if !animated || !keeps || previous_keeps {
            Departure::Detach
        } else {
            Departure::Stay
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Change {
    pub push: bool,
    pub interactive: bool,
    pub attached: bool,
    pub base: f64,
    pub section: Option<f64>,
    pub shift: Option<f64>,
    pub from: f64,
    pub finger: Option<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plan {
    pub incoming_from: f64,
    pub incoming_to: f64,
    pub outgoing_from: f64,
    pub outgoing_to: f64,
    pub duration: f64,
    pub incoming_backdrop: Option<f32>,
    pub outgoing_backdrop: Option<f32>,
    pub fades_incoming: bool,
    pub alpha: f32,
    pub fade_duration: f64,
    pub parks_first: bool,
}

impl Plan {
    pub fn new(stage: StageGeometry, change: Change, incoming: PageMetrics, outgoing: PageMetrics) -> Self {
        let duration = change.section.unwrap_or_else(|| stage.scaled(change.base));
        let staging = Staging::new(change.push, change.interactive, duration);
        let route = stage.transition(change.push, incoming, outgoing, change.from, change.finger, change.shift);
        let (page, alpha, fade_duration) = staging.fade;
        Self {
            incoming_from: route.incoming_from,
            incoming_to: route.incoming_to,
            outgoing_from: route.outgoing_from,
            outgoing_to: route.outgoing_to,
            duration,
            incoming_backdrop: staging.incoming_backdrop,
            outgoing_backdrop: staging.outgoing_backdrop,
            fades_incoming: page == Page::Incoming,
            alpha,
            fade_duration,
            parks_first: staging.parks_before_attach(change.attached),
        }
    }
}
