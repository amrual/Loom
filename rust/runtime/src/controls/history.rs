use std::collections::VecDeque;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Phase {
    #[default]
    Editing,
    Undoing,
    Redoing,
}

pub struct Change<T> {
    pub editor: Option<u64>,
    pub value: T,
}

struct Steps<T> {
    counts: VecDeque<usize>,
    actions: VecDeque<Change<T>>,
}

impl<T> Default for Steps<T> {
    fn default() -> Self {
        Self {
            counts: VecDeque::new(),
            actions: VecDeque::new(),
        }
    }
}

impl<T> Steps<T> {
    fn clear(&mut self) {
        self.counts.clear();
        self.actions.clear()
    }
    fn push(&mut self, open: &mut Vec<Change<T>>) {
        self.counts.push_back(open.len());
        self.actions.extend(open.drain(..));
    }
    fn remove(&mut self, editor: u64) {
        let mut actions = self.actions.iter();
        self.counts.retain_mut(|n| {
            *n = actions
                .by_ref()
                .take(*n)
                .filter(|item| item.editor != Some(editor))
                .count();
            *n != 0
        });
        self.actions.retain(|item| item.editor != Some(editor));
    }
    fn pop(&mut self, into: &mut Vec<Change<T>>) {
        if let Some(n) = self.counts.pop_back() {
            into.extend(self.actions.drain(self.actions.len() - n..));
        }
    }
}

pub struct History<T> {
    past: Steps<T>,
    future: Steps<T>,
    open: Vec<Change<T>>,
    active: Vec<Change<T>>,
    phase: Phase,
    grouping: usize,
    limit: usize,
}
impl<T> History<T> {
    pub fn new(limit: usize) -> Self {
        Self {
            past: Steps::default(),
            future: Steps::default(),
            open: Vec::new(),
            active: Vec::new(),
            phase: Phase::Editing,
            grouping: 0,
            limit,
        }
    }
    pub fn values(&self) -> impl Iterator<Item = &T> {
        self.past
            .actions
            .iter()
            .chain(&self.future.actions)
            .chain(&self.open)
            .chain(&self.active)
            .map(|change| &change.value)
    }

    pub fn phase(&self) -> Phase {
        self.phase
    }
    pub fn level(&self) -> usize {
        self.grouping
    }
    pub fn can_undo(&self, allowed: bool, pending: bool) -> bool {
        allowed && (pending || !self.past.counts.is_empty())
    }
    pub fn can_redo(&self, allowed: bool) -> bool {
        allowed && !self.future.counts.is_empty()
    }
    pub fn begin(&mut self) {
        self.grouping += 1
    }
    pub fn end(&mut self) {
        if self.grouping == 0 {
            return;
        }
        self.grouping -= 1;
        if self.grouping == 0 {
            self.close()
        }
    }
    pub fn add(&mut self, editor: Option<u64>, value: T) {
        self.open.push(Change { editor, value });
        if self.phase == Phase::Editing {
            self.future.clear()
        }
        if self.grouping == 0 {
            self.close()
        }
    }
    fn close(&mut self) {
        if self.open.is_empty() {
            return;
        }
        if self.phase == Phase::Undoing {
            self.future.push(&mut self.open)
        } else {
            self.past.push(&mut self.open);
            if self.past.counts.len() > self.limit
                && let Some(n) = self.past.counts.pop_front()
            {
                self.past.actions.drain(..n);
            }
        }
    }
    pub fn remove(&mut self, editor: u64) {
        self.open.retain(|c| c.editor != Some(editor));
        self.active.retain(|c| c.editor != Some(editor));
        self.past.remove(editor);
        self.future.remove(editor);
    }
    pub fn clear(&mut self) {
        self.open.clear();
        self.past.clear();
        self.future.clear()
    }
    pub fn start(&mut self, next: Phase) -> bool {
        if self.phase != Phase::Editing || next == Phase::Editing {
            return false;
        }
        self.phase = next;
        self.begin();
        if next == Phase::Undoing {
            self.past.pop(&mut self.active)
        } else {
            self.future.pop(&mut self.active)
        }
        true
    }
    pub fn next_action(&mut self) -> Option<Change<T>> {
        if let Some(item) = self.active.pop() {
            return Some(item);
        }
        if self.phase != Phase::Editing {
            self.end();
            self.phase = Phase::Editing;
        }
        None
    }
    pub fn apply(
        &mut self,
        next: Phase,
        allowed: bool,
        close_pending: impl FnOnce(&mut Self),
        mut run: impl FnMut(&mut Self, Change<T>),
    ) -> bool {
        if !allowed || self.phase != Phase::Editing || next == Phase::Editing {
            return false;
        }
        close_pending(self);
        if !self.start(next) {
            return false;
        }
        while let Some(item) = self.next_action() {
            run(self, item)
        }
        true
    }
}

pub mod request {
    pub const TARGET: u32 = 0;
    pub const COMMAND: u32 = 1;
    pub const BEGIN: u32 = 2;
    pub const END: u32 = 3;
    pub const RECORD: u32 = 4;
    pub const REMOVE: u32 = 5;
    pub const CLEAR: u32 = 6;
    pub const UNDO: u32 = 7;
    pub const REDO: u32 = 8;
    pub const NEXT: u32 = 9;
}

#[repr(C)]
#[derive(Default)]
pub struct Status {
    pub action: u64,
    pub released: u64,
    pub level: usize,
    pub applying: bool,
    pub undo: bool,
    pub redo: bool,
}

impl History<u64> {
    pub fn step(&mut self, operation: u32, owner: u64, next: &mut u64, retired: &mut Vec<u8>) -> Status {
        use request::*;
        let mut status = Status::default();
        let mut release = |item: &Change<u64>| {
            if status.released == 0 {
                status.released = item.value;
            } else {
                retired.extend_from_slice(&item.value.to_le_bytes());
            }
        };
        let closes = match operation {
            RECORD => self.grouping == 0,
            END => self.grouping == 1 && !self.open.is_empty(),
            NEXT => self.active.is_empty() && self.phase != Phase::Editing && self.grouping == 1 && !self.open.is_empty(),
            _ => false,
        };
        if closes && self.phase != Phase::Undoing && self.past.counts.len() >= self.limit {
            for item in self.past.actions.iter().take(self.past.counts.front().copied().unwrap_or(0)) {
                release(item);
            }
        }
        match operation {
            BEGIN => self.begin(),
            END => self.end(),
            RECORD => {
                if self.phase == Phase::Editing {
                    self.future.actions.iter().for_each(release);
                }
                status.action = *next;
                *next += 1;
                self.add((owner != 0).then_some(owner), status.action);
            }
            CLEAR | REMOVE => {
                let discard = |item: &&Change<u64>| operation == CLEAR || item.editor == Some(owner);
                self.past.actions.iter().chain(&self.future.actions).chain(&self.open).filter(discard).for_each(&mut release);
                if operation == CLEAR {
                    self.clear();
                } else {
                    self.active.iter().filter(discard).for_each(release);
                    self.remove(owner);
                }
            }
            UNDO | REDO | NEXT => {
                if operation == NEXT || self.start(if operation == UNDO { Phase::Undoing } else { Phase::Redoing }) {
                    status.action = self.next_action().map_or(0, |item| item.value);
                }
            }
            _ => {}
        }
        status.level = self.level();
        status.applying = self.phase() != Phase::Editing;
        status.undo = self.can_undo(true, false);
        status.redo = self.can_redo(true);
        status
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hosted_history_returns_native_actions_on_limit_branch_and_owner_removal() {
        use request::*;
        let (mut history, mut next, mut retired) = (History::new(1), 1, Vec::new());
        let mut step = |op, owner| history.step(op, owner, &mut next, &mut retired);
        assert_eq!(step(BEGIN, 0).level, 1);
        assert_eq!(step(RECORD, 10).action, 1);
        assert_eq!(step(RECORD, 11).action, 2);
        assert!(step(END, 0).undo);
        assert_eq!(step(RECORD, 10).released, 1);
        assert_eq!(step(UNDO, 0).action, 3);
        assert!(step(RECORD, 10).applying);
        assert!(step(NEXT, 0).redo);
        assert_eq!(step(RECORD, 11).released, 4);
        assert_eq!(step(REMOVE, 11).released, 5);
        assert!(!step(CLEAR, 0).undo);
        assert_eq!(retired, 2_u64.to_le_bytes());
    }

    #[test]
    fn limited_steps() {
        for limit in [1, 100] {
            let mut history = History::new(limit);
            for i in 0..limit + 5 {
                history.add(Some(0), i)
            }
            let (mut value, mut steps) = (0, 0);
            while history.can_undo(true, false) {
                history.apply(Phase::Undoing, true, |_| {}, |_, item| value = item.value);
                steps += 1;
            }
            assert_eq!((value, steps), (5, limit));
        }
    }
    #[test]
    fn history_can_be_locked_and_reports_applied_steps() {
        let mut h = History::new(100);
        assert!(h.can_undo(true, true));
        assert!(!h.apply(Phase::Undoing, false, |_| panic!(), |_, _| panic!()));
        assert!(h.apply(
            Phase::Undoing,
            true,
            |h| h.add(None, 1),
            |h, item| {
                assert_eq!(item.value, 1);
                h.add(None, 2);
                assert!(!h.apply(Phase::Redoing, true, |_| panic!(), |_, _| panic!()));
            }
        ));
        assert!(h.can_redo(true));
        assert!(!h.can_redo(false));
        assert!(h.apply(Phase::Redoing, true, |_| {}, |_, v| assert_eq!(v.value, 2)));
    }
    #[test]
    fn removing_an_editor_during_undo_clears_all_its_steps() {
        let mut h = History::new(100);
        h.add(Some(1), 1);
        h.begin();
        h.add(Some(2), 2);
        h.add(Some(1), 3);
        h.add(None, 4);
        h.end();
        h.add(Some(1), 5);
        assert!(h.apply(Phase::Undoing, true, |_| {}, |h, item| h.add(item.editor, item.value)));
        assert!(h.can_redo(true));
        assert!(h.start(Phase::Undoing));
        assert_eq!(h.next_action().unwrap().value, 4);
        h.add(Some(1), 6);
        h.remove(1);
        assert_eq!(h.next_action().unwrap().value, 2);
        assert!(h.next_action().is_none());
        assert!(!h.can_undo(true, false));
        assert!(!h.can_redo(true));
    }

    #[test]
    fn groups_preserve_hosted_and_other_editors() {
        let mut h = History::new(100);
        h.begin();
        h.add(Some(0), 1);
        h.add(Some(1), 2);
        h.begin();
        h.add(None, 3);
        h.end();
        h.end();
        h.remove(0);
        let mut log = Vec::new();
        h.apply(
            Phase::Undoing,
            true,
            |_| {},
            |h, item| {
                log.push(item.value);
                h.add(item.editor, item.value);
            },
        );
        assert_eq!(log, [3, 2]);
        assert!(h.can_redo(true));
        h.add(None, 1);
        assert!(!h.can_redo(true));
    }
}
