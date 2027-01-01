use super::{
    Accessory, Docked, Drag, Drawing, Host, Insets, Mode, Point, Proportion, Rect, Request, Size, Split, Step,
    TrailingHost, max, min,
};

#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    Notice(u8),
    Layout,
    BeginResize,
    EndResize,
    Own(u64),
    WillAppear(u64, bool),
    DidAppear(u64, bool),
    WillDisappear(u64, bool),
    DidDisappear(u64, bool),
    Remove(Removal),
    Raise(u64),
    Resume(Option<u64>),
    Shift(u64, Rect),
    Host { reserved: Option<f64>, docks: bool },
    Slot { pane: u64, leading: f64, trailing: f64, keeps_size: bool },
    Overlay(u64, bool),
    Dock(u64),
    Draw,
    Hold(Rect),
    Mount(u64, Rect),
    Cursor,
    Resize(Point),
    Fold(bool),
    Forget(u64),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Removal {
    pub pane: u64,
    pub leaves: bool,
    pub is_silent: bool,
    pub animated: bool,
    pub is_current: bool,
    pub empties: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ask {
    Look,
    Insert { pane: u64, index: usize, proportion: Proportion, frame: Rect },
    Remove(u64),
    Pane { pane: u64, proportion: Option<Proportion>, accessory: Option<Accessory> },
    Mode(Mode),
    Range(Mode, Proportion),
    Fold,
    Slide { animated: bool, folds: bool },
    BeginSlide,
    Layout(u8),
    Dock(TrailingHost),
    Step,
    Drag(Drag, bool),
    Release,
    Request(Request, Docked),
    Resume(Docked),
}

impl Split {
    pub fn take_acts(&mut self) -> impl Iterator<Item = Act> {
        self.acts.drain(..)
    }

    pub fn act_count(&self) -> usize {
        self.acts.len()
    }

    pub fn tell(&mut self, host: Host, ask: Ask, panes: &[Option<Insets>]) {
        self.set_host(host);
        match ask {
            Ask::Insert { pane, index, proportion, frame } => self.insert(pane, index, proportion, frame),
            Ask::Remove(pane) => self.remove(pane),
            _ => {}
        }
        for (pane, insets) in self.panes.iter_mut().zip(panes) {
            pane.insets = pane.insets.filter(|_| insets.is_some());
        }
        let ran = self.runs;
        match ask {
            Ask::Look => {}
            Ask::Insert { .. } | Ask::Remove(_) => self.draw_acts(),
            Ask::Pane { pane, proportion, accessory } => {
                if let Some(proportion) = proportion {
                    self.set_proportion(pane, proportion);
                }
                self.set_accessory(accessory);
            }
            Ask::Mode(mode) => self.set_mode(mode),
            Ask::Range(mode, range) => self.set_range(mode, range),
            Ask::Fold => self.fold(),
            Ask::Slide { animated, folds } => self.slide(animated, folds),
            Ask::BeginSlide => self.begin_slide(),
            Ask::Layout(phase) => self.lay_out(phase, panes),
            Ask::Dock(host) => self.dock_acts(host, false),
            Ask::Step => self.step(),
            Ask::Drag(drag, is_allowed) => self.drag_acts(drag, is_allowed),
            Ask::Release => {
                if self.release() {
                    self.finish_steps(false);
                    self.draw_acts();
                }
            }
            Ask::Request(request, docked) => self.request_acts(request, docked),
            Ask::Resume(docked) => {
                if let Some(request) = self.take_queued() {
                    self.request_acts(request, docked);
                }
            }
        }
        self.finish_steps(ask == Ask::Step);
        if ran != self.runs {
            self.draw_acts();
        }
        self.forget_acts();
    }

    pub fn frame(&mut self, now: f64) -> bool {
        if !self.runs {
            return false;
        }
        self.host.now = now;
        self.step();
        self.finish_steps(true);
        self.draw_acts();
        self.forget_acts();
        if !self.acts.iter().any(|act| matches!(act, Act::Mount(..))) {
            self.acts.retain(|act| *act != Act::Draw);
        }
        true
    }

    pub fn take_drawing(&mut self) -> Option<Drawing> {
        self.undrawn.take()
    }

    pub fn draw_again(&mut self) {
        self.undrawn.clone_from(&self.drawing);
    }

    fn lay_out(&mut self, first: u8, panes: &[Option<Insets>]) {
        for phase in first..=2 {
            let told = self.acts.len();
            match phase {
                0 => self.follow_width(),
                1 => self.follow_panes(),
                _ => {
                    self.arrange(panes);
                    self.place_acts(0, false);
                }
            }
            self.finish_steps(false);
            let notice = self.acts[told..].iter_mut().rfind(|act| matches!(act, Act::Notice(_)));
            if let Some(notice) = notice.filter(|_| phase < 2) {
                *notice = Act::Notice(phase + 1);
                return;
            }
        }
    }

    fn forget_acts(&mut self) {
        let gone = self.named.extract_if(.., |&mut pane| !self.dock.holds(pane));
        self.acts.extend(gone.map(Act::Forget));
    }

    fn finish_steps(&mut self, moves: bool) {
        while let Some(step) = self.next_step() {
            let act = match step {
                Step::Notice => Act::Notice(0),
                Step::Layout => Act::Layout,
                Step::Move if self.host.awaits_layout || !self.has_content() => Act::Layout,
                Step::Move => {
                    self.place_acts(self.panes.len() - 1, moves);
                    continue;
                }
                Step::Shift => {
                    self.shift_acts();
                    continue;
                }
                Step::Run | Step::Rest => {
                    self.runs = step == Step::Run;
                    continue;
                }
                Step::BeginResize => Act::BeginResize,
                Step::EndResize => Act::EndResize,
                Step::Own(pane) => Act::Own(pane),
                Step::WillAppear(pane, animated) => Act::WillAppear(pane, animated),
                Step::DidAppear(pane, animated) => Act::DidAppear(pane, animated),
                Step::WillDisappear(pane, animated) => Act::WillDisappear(pane, animated),
                Step::DidDisappear(pane, animated) => Act::DidDisappear(pane, animated),
                Step::Detach(pane) => {
                    self.remove_acts(Removal { pane, is_silent: true, ..Removal::default() });
                    continue;
                }
                Step::Remove { pane, leaves, animated } => {
                    self.remove_acts(Removal { pane, leaves, animated, ..Removal::default() });
                    continue;
                }
                Step::Raise(pane) => Act::Raise(pane),
                Step::Resume => Act::Resume(self.queued()),
            };
            self.acts.push(act);
        }
    }

    fn place_acts(&mut self, first: usize, moves: bool) {
        let trailing = self.trailing();
        let reserves = trailing.reserved.is_some() && self.host.has_owner;
        if self.has_content() && !trailing.is_suspended && self.host.has_owner {
            self.acts.push(Act::Host { reserved: trailing.reserved, docks: trailing.pane.is_some() });
        }
        for index in first..self.panes.len() {
            let (place, pane) = (self.place(index), &self.panes[index]);
            if place.has_slot {
                self.acts.push(Act::Slot {
                    pane: pane.id,
                    leading: place.leading,
                    trailing: place.trailing,
                    keeps_size: pane.drawn == place.frame.size,
                });
            }
        }
        let Some(pane) = trailing.pane else {
            return self.draw_acts();
        };
        if moves && let Some((_, host)) = self.host_of_dock.filter(|(known, _)| *known == (pane, reserves)) {
            return self.dock_acts(host, true);
        }
        self.host_of_dock = None;
        if reserves {
            self.draw_acts();
            self.acts.extend([Act::Overlay(pane, trailing.overlays), Act::Dock(pane)]);
        } else {
            self.acts.push(Act::Overlay(pane, trailing.overlays));
            let host = TrailingHost { size: self.host.size, top: 0., insets: self.host.dock_insets, is_split: true };
            self.dock_acts(host, false);
        }
    }

    fn dock_acts(&mut self, host: TrailingHost, moves: bool) {
        let trailing = self.trailing();
        let Some(pane) = trailing.pane else { return };
        let was = self.dock_size();
        let frame = self.dock(host);
        self.host_of_dock = Some(((pane, trailing.reserved.is_some() && self.host.has_owner), host));
        self.draw_acts();
        if !host.is_split {
            self.acts.push(Act::Hold(frame));
        }
        let comes = !self.mounted.contains(&pane);
        if comes {
            self.mounted.push(pane);
        }
        if comes || !moves {
            self.acts.push(Act::Mount(pane, frame));
        }
        if comes || !moves || was != frame.size {
            self.shift_acts();
        }
        self.replace();
    }

    fn draw_acts(&mut self) {
        if let Some(drawing) = self.draw() {
            self.undrawn = Some(drawing);
            self.acts.push(Act::Draw);
        }
    }

    fn shift_acts(&mut self) {
        let Size { width, height } = self.dock_size();
        for &pane in &self.mounted {
            self.acts.push(Act::Shift(pane, Rect::new(self.shift(pane, width), 0., width, height)));
        }
    }

    fn remove_acts(&mut self, removal: Removal) {
        let Some(index) = self.mounted.iter().position(|&pane| pane == removal.pane) else { return };
        self.mounted.remove(index);
        let is_empty = self.mounted.is_empty();
        let draws = is_empty && self.undock();
        let is_current = self.current() == Some(removal.pane);
        self.acts.push(Act::Remove(Removal { is_current, empties: is_empty && !draws, ..removal }));
        if draws {
            self.draw_acts();
        }
    }

    fn drag_acts(&mut self, drag: Drag, is_allowed: bool) {
        let dragged = self.drag(drag, is_allowed);
        self.finish_steps(false);
        if dragged.is_held {
            self.acts.push(Act::Cursor);
        }
        if dragged.resizes {
            let raw = dragged.point;
            match self.host.column_minimums {
                Some(minimums) if !self.host.folds => {
                    let fixed = self.current_accessory_width();
                    let maximum = self.host.size.width - minimums.content - fixed;
                    let width = min(max(raw.x - fixed, minimums.list), maximum);
                    self.acts.push(Act::Resize(Point { x: width.round(), y: raw.y }));
                }
                Some(_) => {}
                None => self.acts.push(Act::Resize(raw)),
            }
            self.acts.extend(self.folds_at(raw.x).map(Act::Fold));
        }
    }

    fn request_acts(&mut self, request: Request, docked: Docked) {
        if !docked.has_current {
            let current = self.current();
            self.mounted.retain(|&pane| Some(pane) != current);
        }
        self.named.extend(request.pane.filter(|pane| !self.named.contains(pane)));
        self.request(request, docked);
    }
}
