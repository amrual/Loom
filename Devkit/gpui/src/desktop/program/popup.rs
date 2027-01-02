use super::{super::{field::REPEATED_TEXT, window}, Call, Input, Own, Page, Program, Running, View, input::{COMMAND, CONTROL, HELD, OPTION, Reader, SHIFT, documented, flags}};
use loom_bridge::{
    Environment, Frame, MenuKey, MenuPoint, MenuRect, MenuSize, Opening, Point, Trust, UnicodeMenuText, commands::control, keyboard,
    menu_places::{INSET, Place},
    menu_rows,
    menu_levels::{Change, Due, ENABLED, INERT, KeyAction, MenuStack, Pointer, Row, SEPARATOR, Spot},
    submenu::{self, Activation, Focus},
    with_page,
};
use std::rc::{Rc, Weak};

const LEAST_WIDTH: f64 = 100.;
const MOST_HEIGHT: f64 = 600.;
const SCREEN: f64 = 200.;
const LEAST_ROOM: f64 = 60.;
const BESIDE_TITLE: f64 = 150.;
const DRAGGED: f64 = 3.;
const PRESSED_LONG: f64 = 0.3;
const MOST_DUE: usize = 16;
const UNLIMITED: f64 = -1.;
const NOWHERE: MenuRect = MenuRect::new(0., 0., f64::NAN, 0.);

pub trait MenuRows {
    fn rows(&self, level: u64) -> Vec<Row>;
    fn show(&self, level: u64, work: &mut dyn FnMut(Input<'_>));
    fn picks(&self, level: u64, row: usize) -> bool;
}

#[derive(Clone, Copy)]
pub enum MenuAnswer<'a> {
    Picked { level: u64, row: usize },
    Hovered { level: u64, row: usize },
    Tile(Input<'a>),
    Slid(&'a [Input<'a>]),
    More(u64),
    Closed,
}

#[derive(Clone)]
pub struct MenuPage {
    pub bytes: Rc<[u8]>,
    pub environment: Rc<dyn Fn(bool) -> Result<Environment<'static>, String>>,
}

pub struct Anchor<'a> {
    pub id: &'a str,
    pub x: f64,
    pub y: f64,
}

#[derive(Clone)]
struct Level {
    page: Page,
    source: u64,
    frame: MenuRect,
}

impl Level {
    fn corner(&self) -> [f64; 2] {
        [self.frame.min_x(), -self.frame.max_y()]
    }

    fn local(&self, [x, y]: [f64; 2]) -> [f64; 2] {
        let [left, top] = self.corner();
        [x - left, y - top]
    }

    fn contains(&self, at: [f64; 2]) -> bool {
        let [x, y] = self.local(at);
        (INSET..self.frame.width() - INSET).contains(&x) && (INSET..self.frame.height() - INSET).contains(&y)
    }

    fn set_row(&self, slot: &str, row: Option<usize>) {
        self.page.set(slot, Input::Int(row.map_or(-1, |row| row as i64)));
    }
}

#[derive(Clone, Copy)]
struct OpeningPress {
    start: [f64; 2],
    under: Option<(usize, usize)>,
    covers: bool,
    has_left: bool,
    is_dragged: bool,
}

pub(super) struct Popup {
    stack: MenuStack,
    levels: Vec<Level>,
    rows: Rc<dyn MenuRows>,
    hears_hover: bool,
    stays: bool,
    is_sliding: bool,
    is_released: bool,
    trigger: [f64; 2],
    opened: f64,
    pointer: Option<[f64; 2]>,
    over: Option<usize>,
    pressed: Option<usize>,
    opening: Option<OpeningPress>,
}

struct Listener {
    owner: Weak<Running>,
    level: usize,
    source: u64,
}

impl Program for Listener {
    fn event(&mut self, _: &Page, name: &str, args: &[Input<'_>]) {
        if let Some(owner) = self.owner.upgrade() {
            Page(owner).hear_menu(self.level, self.source, name, args);
        }
    }

    fn call(&mut self, _: &Page, _: Call, _: &str, _: &[Input<'_>]) {}
}

fn turned([x, y]: [f64; 2]) -> MenuPoint {
    MenuPoint { x, y: -y }
}

impl Page {
    pub(super) fn has_popup(&self) -> bool {
        self.0.popup.borrow().is_some()
    }

    fn popup<T>(&self, work: impl FnOnce(&mut Popup) -> T) -> Option<T> {
        self.0.popup.borrow_mut().as_mut().map(work)
    }

    fn level(&self, at: usize) -> Option<Level> {
        self.0.popup.borrow().as_ref()?.levels.get(at).cloned()
    }

    pub(super) fn element_frame(&self, id: &str) -> Option<Frame> {
        with_page(self.0.id, |page| {
            let instance = page.named_instance(id)?;
            page.visible_frame(instance, None, Some(0.)).ok()?
        })?
    }

    fn new_level(&self, rows: &dyn MenuRows, source: u64, at: usize) -> Result<(Page, [f64; 2]), String> {
        let MenuPage { bytes, environment } = self.0.menu.clone().ok_or("the program has no page for menus")?;
        let view = self.0.view.get();
        let room = (view.size[0] - BESIDE_TITLE).max(LEAST_ROOM);
        let mut made = Err("the menu has no rows".to_owned());
        rows.show(source, &mut |items| {
            let program = Box::new(Listener { owner: Rc::downgrade(&self.0), level: at, source });
            let state = [("items", items), ("room", Input::Double(room)), ("dark", Input::Bool(view.is_dark))];
            made = environment(view.is_dark).and_then(|environment| {
                let opening = Opening { bytes: &bytes, trust: Trust::App, state: &state, functions: &[], environment, view, sounds: None, fonts: &[] };
                Page::begin(opening, Own { background: None, panels: self.0.panels, menu: None, program, is_inner: false })
            });
        });
        let page = made?;
        let size = self.fit(&page);
        Ok((page, size))
    }

    fn fit(&self, page: &Page) -> [f64; 2] {
        let [width, height] = self.0.view.get().size.map(|side| side + SCREEN - 2. * INSET);
        page.0.view.set(View { now: self.0.view.get().now, ..page.0.view.get() });
        page.render();
        let measure = |most: f64| {
            let answer = page.ask(&[Input::Text("measure"), Input::Double(most), Input::Double(UNLIMITED)]).unwrap_or_default();
            Reader(&answer).pair().unwrap_or_default().map(|side| side - 2. * INSET)
        };
        let free = measure(UNLIMITED);
        let limit = submenu::width_limit(width, LEAST_WIDTH).unwrap_or(f64::INFINITY);
        let [x, y] = if free[0] > limit { measure(limit + 2. * INSET) } else { free };
        let (size, scrolls) = submenu::size(Point { x, y }, LEAST_WIDTH, MOST_HEIGHT, Point { x: width, y: height }, []);
        page.set("scrolls", Input::Bool(scrolls));
        page.0.view.set(View { size: [size.x + 2. * INSET, size.y + 2. * INSET], ..page.0.view.get() });
        page.render();
        [size.x, size.y]
    }

    fn menu_place(&self, [width, height]: [f64; 2], change: impl FnOnce(&mut Place)) -> MenuRect {
        let view = self.0.view.get();
        let window = MenuRect::new(0., -view.size[1], view.size[0], view.size[1]);
        let mut place = Place {
            shown: NOWHERE,
            row: NOWHERE,
            button: NOWHERE,
            source: NOWHERE,
            parent: NOWHERE,
            owner: window,
            screen: window,
            trigger: MenuPoint::default(),
            pointer: MenuPoint::default(),
            content: MenuSize { width, height },
            row_size: MenuSize::default(),
            panel: MenuSize::default(),
            strip: MenuSize::default(),
            extra: 0.,
            event: 0,
            numbered: false,
            bottom: false,
            stays: false,
            inside: false,
            full: false,
            rtl: view.is_right_to_left,
            outer: false,
        };
        change(&mut place);
        place.placed().frame
    }

    pub fn open_menu(&self, rows: Rc<dyn MenuRows>, anchor: Option<Anchor<'_>>, hears_hover: bool) -> Result<bool, String> {
        self.0.popup.take();
        let first = rows.rows(0);
        if first.is_empty() {
            return Ok(false);
        }
        let (page, size) = self.new_level(&*rows, 0, 0)?;
        let view = self.0.view.get();
        let pointer = self.0.hands.pointer.get();
        let anchored = anchor.and_then(|anchor| {
            let frame = self.element_frame(anchor.id)?;
            let width = size[0].max(LEAST_WIDTH) + 2.;
            let x = if view.is_right_to_left { frame.x + frame.width - anchor.x + width } else { frame.x + anchor.x - width };
            Some([x, frame.y + anchor.y])
        });
        let trigger = anchored.or(self.0.hands.keyed.get()).or(pointer).unwrap_or(view.size.map(|side| side / 2.));
        let stays = anchored.is_some();
        let is_held = self.tree().iter().any(|page| page.0.hands.is_pressed.get());
        let frame = self.menu_place(size, |place| (place.trigger, place.stays) = (turned(trigger), stays));
        let mut stack = MenuStack::new(true);
        stack.rows(0, first, None, None, false, view.now);
        let levels = vec![Level { page, source: 0, frame }];
        let opening = pointer.filter(|_| is_held).map(|start| OpeningPress {
            start, under: None, covers: levels[0].contains(start), has_left: false, is_dragged: false,
        });
        let start = opening.map(|press| press.start);
        self.0.popup.replace(Some(Popup {
            stack, levels, rows, hears_hover, stays, is_sliding: false, is_released: false, trigger, opened: view.now, pointer, over: None, pressed: None, opening,
        }));
        if let Some(start) = start {
            let under = self.row_at(start);
            self.popup(|popup| popup.opening.as_mut().map(|press| press.under = under));
        }
        self.0.hands.is_pressed.set(false);
        self.touch([0.; 2], 0, &[Input::Int(control::CANCEL_PRESS), Input::Bool(true)]);
        window::loom_host_redraw();
        self.tell();
        Ok(true)
    }

    pub fn update_menu(&self, rows: Rc<dyn MenuRows>) {
        if !self.has_popup() {
            return;
        }
        if rows.rows(0).is_empty() {
            return self.close_menu();
        }
        let is_sliding = self.popup(|popup| {
            popup.rows = rows.clone();
            popup.is_sliding
        });
        let mut at = 0;
        while let Some(level) = self.level(at) {
            if is_sliding == Some(false) {
                level.page.set("live", Input::Null);
            }
            let now = self.0.view.get().now;
            let Some(answer) = self.popup(|popup| popup.stack.rows(at, rows.rows(level.source), None, None, false, now)) else { return };
            self.apply(answer.change, Some(at), true);
            if answer.change.dismiss == Some(at) {
                break;
            }
            rows.show(level.source, &mut |items| _ = level.page.set("items", items));
            self.resize_level(at);
            if let Some(row) = answer.present {
                self.open_submenu(at, row, false);
            }
            at += 1;
        }
        window::loom_host_redraw();
    }

    fn resize_level(&self, at: usize) {
        let Some(level) = self.level(at) else { return };
        let size = self.fit(&level.page);
        let parent = at.checked_sub(1).and_then(|at| self.level(at)).map_or(NOWHERE, |level| level.frame);
        let stays = self.popup(|popup| popup.stays) == Some(true);
        let frame = self.menu_place(size, |place| (place.shown, place.parent, place.stays) = (level.frame, parent, stays));
        self.popup(|popup| popup.levels[at].frame = frame);
    }

    pub(super) fn close_menu(&self) {
        if self.end_menu() {
            self.0.answers.borrow_mut().push_back(MenuAnswer::Closed);
            self.tell();
        }
    }

    fn end_menu(&self) -> bool {
        let Some(popup) = self.0.popup.take() else { return false };
        self.0.hands.pointer.set(popup.pointer);
        self.0.hands.is_uncovered.set(true);
        self.changed();
        true
    }

    fn tell_menu(&self, answer: MenuAnswer<'_>) {
        let was_told = self.0.is_told.replace(true);
        if let Ok(mut program) = self.0.program.try_borrow_mut() {
            program.menu(self, answer);
        }
        self.0.is_told.set(was_told);
        self.tell();
    }

    fn hear_menu(&self, at: usize, source: u64, name: &str, args: &[Input<'_>]) {
        match (name, args) {
            ("menuPick", [Input::Int(row)]) => self.activate(at, *row as usize, true),
            ("menuOpen", [Input::Int(row)]) => self.activate(at, *row as usize, false),
            ("menuLoadMore", _) => {
                self.0.answers.borrow_mut().push_back(MenuAnswer::More(source));
                if self.level(at).is_some() {
                    self.tell();
                }
            }
            ("tile", [id]) => {
                if self.end_menu() {
                    self.tell_menu(MenuAnswer::Tile(*id));
                }
            }
            ("slid", [_, _, _, is_final]) => {
                self.popup(|popup| popup.is_sliding = !matches!(is_final, Input::Bool(true)));
                self.tell_menu(MenuAnswer::Slid(args));
            }
            _ => (),
        }
    }

    fn activate(&self, at: usize, row: usize, by_mouse: bool) {
        let Some((action, source, rows)) = self.popup(|popup| {
            let source = popup.levels.get(at).map(|level| level.source);
            (popup.stack.activate(at, row, by_mouse), source, popup.rows.clone())
        }) else {
            return;
        };
        match (action, source) {
            (Activation::Submenu(focus), _) => self.open_submenu(at, row, focus == Focus::Keyboard),
            (Activation::Pick, Some(level)) if rows.picks(level, row) && self.end_menu() => self.tell_menu(MenuAnswer::Picked { level, row }),
            _ => (),
        }
    }

    fn open_submenu(&self, at: usize, row: usize, by_keyboard: bool) {
        let Some(level) = self.level(at) else { return };
        let Some((rows, source, child, pointer)) = self.popup(|popup| {
            let source = popup.rows.rows(level.source).get(row).map_or(0, |row| row.source);
            (popup.rows.clone(), source, popup.stack.child(at, row, source == 0, false, by_keyboard), popup.pointer)
        }) else {
            return;
        };
        self.apply(child.change, child.change.selected.map(|_| at + 1), true);
        if !child.open {
            return;
        }
        let Some(item) = level.page.element_frame(&format!("menu.{row}")) else { return self.close_menu() };
        let Ok((page, size)) = self.new_level(&*rows, source, at + 1) else { return };
        let now = self.0.view.get().now;
        let from = pointer.map(|[x, y]| Point { x, y: -y });
        let answer = self.popup(|popup| {
            let opened = popup.stack.rows(at + 1, rows.rows(source), Some(row), from, by_keyboard, now).change;
            [popup.stack.select(at, Some(row), by_keyboard), opened]
        });
        let Some([lit, opened]) = answer else { return };
        self.apply(lit, Some(at), true);
        let [left, top] = level.corner();
        let frame = self.menu_place(size, |place| {
            place.row = MenuRect::new(left + item.x, -(top + item.y + item.height), item.width, item.height);
            place.row_size = MenuSize { width: item.width, height: item.height };
            place.parent = level.frame;
        });
        self.popup(|popup| popup.levels.push(Level { page, source, frame }));
        self.apply(opened, Some(at + 1), true);
        window::loom_host_redraw();
        self.tell();
    }

    fn apply(&self, change: Change, to: Option<usize>, is_animated: bool) {
        if let Some(from) = change.dismiss {
            let dropped = self.popup(|popup| {
                popup.over = popup.over.filter(|over| *over < from);
                popup.pressed = popup.pressed.filter(|pressed| *pressed < from);
                popup.levels.split_off(from.min(popup.levels.len()))
            });
            drop(dropped);
            if change.parent_cleared && let Some(last) = from.checked_sub(1).and_then(|last| self.level(last)) {
                last.set_row("selected", None);
            }
        }
        if let Some(level) = to.and_then(|to| self.level(to)) {
            if let Some(hovered) = change.hovered {
                level.set_row("hovered", hovered);
            }
            if let Some(selected) = change.selected {
                level.set_row("selected", selected);
                if let Some(row) = selected.filter(|_| change.reveal) {
                    let scale = level.page.0.view.get().scale;
                    with_page(level.page.0.id, |page| page.reveal_row(&format!("menu.{row}"), scale, is_animated, false));
                }
            }
        }
        window::loom_host_redraw();
    }

    fn level_at(&self, at: [f64; 2]) -> Option<usize> {
        self.0.popup.borrow().as_ref()?.levels.iter().rposition(|level| level.contains(at))
    }

    pub(super) fn over_popup<T>(&self, at: [f64; 2], work: impl FnOnce(&Page, [f64; 2]) -> T) -> Option<T> {
        let level = self.level(self.level_at(at)?)?;
        let answer = work(&level.page, level.local(at));
        window::loom_host_redraw();
        Some(answer)
    }

    pub(super) fn menu_under(&self) -> Option<Page> {
        let pointer = self.0.popup.borrow().as_ref()?.pointer?;
        Some(self.level(self.level_at(pointer)?)?.page)
    }

    pub(super) fn point_at_popup(&self, kind: u32, at: [f64; 2], button: u32, clicks: u32, modifiers: u32) {
        if kind == 5 {
            return self.close_menu();
        }
        let pressed = self.popup(|popup| {
            popup.pointer = (kind != 3).then_some(at);
            if kind == 4 {
                (popup.opening, popup.is_released) = (None, true);
            }
            popup.pressed
        });
        let under = self.level_at(at);
        let hold = pressed.flatten().and_then(|pressed| self.level(pressed));
        match kind {
            0 | 3 | 4 => {
                if kind == 0 && button == 1 {
                    self.drag_opening(at);
                }
                if let Some(level) = hold {
                    return level.page.pointer(kind, level.local(at), button, clicks, modifiers);
                }
                self.move_over(under.filter(|_| kind == 0), at, modifiers, false);
            }
            1 => {
                let Some(level) = under.and_then(|under| self.level(under)) else { return self.close_menu() };
                self.popup(|popup| (popup.pressed, popup.is_released, popup.opening) = (under, true, None));
                level.page.pointer(kind, level.local(at), button, clicks, modifiers);
            }
            2 => {
                self.popup(|popup| popup.pressed = None);
                if let Some(level) = hold {
                    return level.page.pointer(kind, level.local(at), button, clicks, modifiers);
                }
                self.release_over(under, at);
            }
            _ => (),
        }
    }

    fn row_at(&self, at: [f64; 2]) -> Option<(usize, usize)> {
        let level = self.level_at(at)?;
        Some((level, self.rows_under(level, at, false).hovered?))
    }

    fn drag_opening(&self, at: [f64; 2]) -> Option<(usize, usize)> {
        let row = self.row_at(at);
        self.popup(|popup| {
            let press = popup.opening.as_mut()?;
            press.has_left |= row != press.under;
            press.is_dragged |= (at[0] - press.start[0]).hypot(at[1] - press.start[1]) >= DRAGGED;
            row.filter(|_| press.has_left && press.is_dragged)
        })?
    }

    fn release_over(&self, under: Option<usize>, at: [f64; 2]) {
        if self.popup(|popup| popup.opening.is_some()) == Some(true) {
            let row = self.drag_opening(at);
            self.popup(|popup| (popup.opening, popup.is_released) = (None, true));
            if let Some((level, row)) = row {
                self.activate(level, row, true);
            }
            return;
        }
        let now = self.0.view.get().now;
        let is_dragged = self.popup(|popup| {
            let [x, y] = [at[0] - popup.trigger[0], at[1] - popup.trigger[1]];
            let is_first = !std::mem::replace(&mut popup.is_released, true);
            is_first && x.hypot(y) >= DRAGGED && now - popup.opened >= PRESSED_LONG
        });
        if is_dragged == Some(true)
            && let Some(under) = under
            && let Some(row) = self.rows_under(under, at, false).hovered
        {
            self.activate(under, row, true);
        }
    }

    fn rows_under(&self, level: usize, at: [f64; 2], highlights: bool) -> submenu::Rows {
        let popup = self.0.popup.borrow();
        let Some((popup, shown)) = popup.as_ref().and_then(|popup| Some((popup, popup.levels.get(level)?))) else { return submenu::Rows::default() };
        let [x, y] = shown.local(at);
        menu_rows(shown.page.0.id, &popup.stack.flags(level).collect::<Vec<_>>(), Point { x, y }, highlights)
    }

    fn move_over(&self, under: Option<usize>, at: [f64; 2], modifiers: u32, is_rested: bool) {
        let now = self.0.view.get().now;
        let Some((before, hears_hover)) = self.popup(|popup| (std::mem::replace(&mut popup.over, under), popup.hears_hover)) else { return };
        if let Some(before) = before.filter(|_| before != under)
            && let Some(level) = self.level(before)
        {
            level.page.pointer(3, [0.; 2], 0, 0, 0);
            if let Some(change) = self.popup(|popup| popup.stack.exited(before, hears_hover, now)) {
                self.apply(change, Some(before), true);
            }
        }
        let Some((under, level)) = under.and_then(|under| Some((under, self.level(under)?))) else { return };
        if !is_rested {
            level.page.pointer(0, level.local(at), 0, 0, modifiers);
        }
        let rows = self.rows_under(under, at, true);
        let submenu = self.level(under + 1).map_or(Frame::default(), |child| {
            let frame = child.frame.inset(INSET, INSET);
            Frame { x: frame.min_x(), y: frame.min_y(), width: frame.width(), height: frame.height() }
        });
        let event = Pointer { rows, at: Point { x: at[0], y: -at[1] }, submenu, handles_hover: hears_hover, rested: is_rested };
        if let Some(answer) = self.popup(|popup| popup.stack.pointer(under, event, now)) {
            self.apply(answer.change, Some(under), true);
        }
    }

    pub(super) fn press_popup_key(&self, name: &str, modifiers: u32) {
        let is_command = modifiers & (CONTROL | COMMAND) != 0;
        let is_letter = name.chars().count() == 1;
        if is_letter && !is_command {
            return;
        }
        let shortcut = [("s", "⌘S"), ("c", "⌘C"), ("e", "⌘E"), ("r", "⌘R")].into_iter().find(|(letter, _)| *letter == name);
        let shortcut = shortcut.filter(|_| modifiers & (SHIFT | OPTION) == 0).map(|(_, shortcut)| shortcut);
        const HELD_KEYS: i64 = (keyboard::SHIFT | keyboard::OPTION | keyboard::COMMAND) as i64;
        let held = (flags(modifiers) & HELD_KEYS) as u32;
        self.press_in_popup(MenuKey {
            name: if is_letter { "" } else { documented(name) },
            characters: if name == "space" { " " } else { "" },
            flags: if is_command { keyboard::COMMAND } else { 0 },
            repeat: modifiers & HELD != 0,
            return_flags: (name == "enter").then_some(held),
            shortcut,
        });
    }

    pub(super) fn type_in_popup(&self, kind: u32, text: &str) {
        if kind == 0 || kind == REPEATED_TEXT {
            let name = if text == " " { "space" } else { "" };
            self.press_in_popup(MenuKey { name, characters: text, repeat: kind == REPEATED_TEXT, ..MenuKey::default() });
        }
    }

    fn press_in_popup(&self, key: MenuKey<'_>) {
        let view = self.0.view.get();
        let shortcut = key.shortcut;
        let answer = self.popup(|popup| (popup.levels.len() - 1, popup.stack.key(&UnicodeMenuText, key, view.is_right_to_left, view.now)));
        let Some((last, answer)) = answer else { return };
        let is_back = matches!(answer.action, KeyAction::Back);
        let opens = matches!(answer.action, KeyAction::Activate(_));
        self.apply(answer.change, if is_back { last.checked_sub(1) } else { Some(last) }, !opens);
        match answer.action {
            KeyAction::Close => self.close_menu(),
            KeyAction::Activate(row) => self.activate(last, row, false),
            KeyAction::Shortcut => self.press_shortcut(last, shortcut.unwrap_or_default()),
            _ => (),
        }
    }

    fn press_shortcut(&self, last: usize, shortcut: &str) {
        let now = self.0.view.get().now;
        let answer = self.popup(|popup| {
            let level = popup.levels.get(last)?;
            let rows = popup.rows.rows(level.source);
            let row = rows.iter().rposition(|row| row.flags & (SEPARATOR | INERT | ENABLED) == ENABLED && row.equivalent == shortcut)?;
            let change = popup.stack.select(last, Some(row), true);
            popup.stack.shortcut(last, row, now);
            Some(change)
        });
        if let Some(change) = answer.flatten() {
            self.apply(change, Some(last), true);
        }
    }

    pub(super) fn run_menu(&self) {
        let now = self.0.view.get().now;
        for _ in 0..MOST_DUE {
            let due = self.popup(|popup| {
                let Popup { stack, levels, pointer, .. } = popup;
                if stack.wake(now).is_none_or(|left| left > 0.) {
                    return None;
                }
                Some(stack.due(now, |level, flags| {
                    let Some((level, at)) = levels.get(level).zip(*pointer) else { return Spot::default() };
                    let [x, y] = level.local(at);
                    Spot { row: menu_rows(level.page.0.id, flags, Point { x, y }, false).hovered, inside: level.contains(at) }
                }))
            });
            let Some(due) = due.flatten() else { break };
            match due {
                Due::Nothing => (),
                Due::Open { level, row } => self.open_submenu(level, row, false),
                Due::Rest { level } => {
                    if let Some(at) = self.popup(|popup| popup.pointer).flatten() {
                        self.move_over(Some(level), at, 0, true);
                    }
                }
                Due::Hover { level, row } => {
                    if let Some(level) = self.level(level) {
                        self.tell_menu(MenuAnswer::Hovered { level: level.source, row });
                    }
                }
                Due::Close => self.close_menu(),
                Due::Shortcut { level, row } => self.activate(level, row, false),
                Due::Cancel(change) => self.apply(change, None, true),
            }
        }
    }

    pub(super) fn show_popup(&self) -> f64 {
        let main = self.0.view.get();
        let mut soonest = f64::INFINITY;
        let mut at = 0;
        while let Some(Level { page, frame, .. }) = self.level(at) {
            page.0.view.set(View { size: page.0.view.get().size, ..main });
            page.render();
            page.follow();
            let [width, height] = [frame.width(), frame.height()].map(|side| side as f32);
            let [x, y] = [frame.min_x(), -frame.max_y()].map(|side| side as f32);
            window::loom_host_page_place(page.0.id, width, height, main.scale as f32, x, y, 1., 1., false, 0, c"".into(), 0., 0., 0, 0, 0);
            soonest = soonest.min(page.deadline()).min(page.hold());
            at += 1;
        }
        let wake = self.popup(|popup| popup.stack.wake(main.now)).flatten();
        wake.map_or(soonest, |left| soonest.min(main.now + left))
    }

    pub(super) fn menu_focus(&self) -> Option<(usize, u32)> {
        let (at, row) = self.popup(|popup| (0..popup.levels.len()).rev().find_map(|at| Some((at, popup.stack.selected(at)?))))??;
        let instance = self.level(at)?.page.with(|page| page.named_instance(&format!("menu.{row}")))??;
        Some((at, instance))
    }

    pub(super) fn levels(&self) -> Vec<(Page, [f64; 2])> {
        let popup = self.0.popup.borrow();
        popup.iter().flat_map(|popup| &popup.levels).map(|level| (level.page.clone(), level.corner())).collect()
    }
}
