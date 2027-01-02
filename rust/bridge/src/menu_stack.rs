use crate::menu;
use crate::scroll::ControlRect;
use crate::{FAILED_ANSWER, LoomBridgeAnswer, keep, with};
use loom_runtime::controls::{
    Point,
    input_keys,
    menu::{Equivalent, MenuKey, UnicodeMenuText},
    menu_stack::{Change, Due, KeyAction, Loaded, MenuStack, Pointer, Row, Spot},
    submenu::{Activation, Focus, Rows},
};
use loom_runtime::model::Frame;
use std::sync::{LazyLock, Mutex, PoisonError};
use std::time::Instant;

fn now() -> f64 {
    static START: LazyLock<Instant> = LazyLock::new(Instant::now);
    START.elapsed().as_secs_f64()
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct RowText {
    id: u64,
    source: u64,
    title: u32,
    equivalent: u32,
    flags: u8,
}

/// The kinds of `Event`, in the order of `loom_menu.h`.
pub const ROWS: isize = 0;
pub const SELECT: isize = 1;
pub const POINTER: isize = 2;
pub const EXITED: isize = 3;
pub const DUE: isize = 4;
pub const ACTIVATE: isize = 5;
pub const SHORTCUT: isize = 6;
pub const KEY: isize = 7;
pub const CHILD: isize = 8;
pub const LOADED: isize = 9;
pub const ROUTE: isize = 10;
pub const STATE: isize = 11;
pub const HIT: isize = 12;
pub const PRESS: isize = 13;
pub const DRAG: isize = 14;
pub const OUTSIDE: isize = 15;

/// What a key or a deadline asks for, in the order of `loom_menu.h`.
pub const PASS: u8 = 0;
pub const OPEN: u8 = 1;
pub const REST: u8 = 2;
pub const HOVER: u8 = 3;
pub const CLOSE: u8 = 4;
pub const SHORTCUT_DUE: u8 = 5;
pub const TAKEN: u8 = 6;
pub const SELECTED: u8 = 7;
pub const PICK: u8 = 8;
pub const EQUIVALENT: u8 = 9;

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Outside {
    pub same_button: bool,
    pub drag: bool,
    pub up: bool,
}

/// One thing that happened to an open menu; a kind reads only its own part.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Event {
    pub kind: isize,
    pub level: usize,
    pub row: isize,
    pub reveals: bool,
    pub mouse: bool,
    pub covered: bool,
    pub outside: Outside,
    pub opening: Opening,
    pub pointer: PointerEvent,
    pub exit: Exit,
    pub stroke: Stroke,
    pub arrival: Arrival,
    pub child: Child,
    /// What the window system did: for `ROUTE`, and for a key that the monitor saw.
    pub seen: Seen,
}

/// The one entry of an open menu. `new` and `text` belong to new rows and keys, `spots`
/// to the deadline, `path` to the deadline and a pick.
pub fn event(
    id: u64,
    event: &Event,
    new: &[RowText],
    spots: &[PointerSpot],
    text: &str,
    path: &mut [usize],
) -> Step {
    let (level, row) = (event.level, event.row);
    match event.kind {
        ROWS => rows(id, level, event.opening, new, text),
        SELECT => select(id, level, row, event.reveals),
        POINTER => pointer(id, level, event.pointer),
        EXITED => exited(id, level, event.exit),
        DUE => due(id, spots, path),
        ACTIVATE => index(row).map_or(Step::NONE, |row| activate(id, level, row, event.mouse, path)),
        SHORTCUT => on(id, |stack| shortcut(stack, level, text)),
        KEY => seen_key(id, event.seen, event.stroke, text),
        CHILD => child(id, level, row, event.child),
        LOADED => loaded(id, level, row, event.arrival),
        ROUTE => route(id, event.seen),
        OUTSIDE => {
            let Outside { same_button, drag, up } = event.outside;
            let (swallow, cleared) = loom_runtime::controls::menu_events::outside_monitor(same_button, drag, up);
            Step { swallow, cleared, ..Step::NONE }
        }
        HIT | PRESS | DRAG => on(id, |stack| {
            let p = event.pointer;
            let hit = if p.page == 0 { menu::HitRow::EMPTY } else {
                menu::live_rows(p.page, stack.flags(level), p.x, p.y, p.handles)
            };
            if event.kind == PRESS {
                stack.begin_press(level, index(hit.hovered), event.covered);
            } else if event.kind == DRAG && !stack.drag(level, index(hit.hovered)) {
                return Step::NONE;
            }
            Step { hovered: hit.hovered, selected: hit.highlighted, ..Step::NONE }
        }),
        STATE => on(id, |stack| Step {
            selected: output(stack.selected(level)),
            hovered: output(stack.hovered(level)),
            ..Step::NONE
        }),
        _ => Step::NONE,
    }
}

/// What an event changed. -1 is no row or level. `wake` is the seconds until the next
/// deadline: -1 is none, -2 keeps the one that runs.
#[repr(C)]
pub struct Step {
    stack: LoomBridgeAnswer,
    revision: u64,
    load: u64,
    selected: isize,
    hovered: isize,
    dismiss: isize,
    child_parent: isize,
    present: isize,
    level: isize,
    wake: f64,
    row: isize,
    action: u8,
    selects: bool,
    reveals: bool,
    hovers: bool,
    cleared: bool,
    opens: bool,
    swallow: bool,
    interacted: bool,
    consume_token: bool,
    routed: bool,
}

impl Step {
    pub const NONE: Self = Self {
        stack: FAILED_ANSWER,
        revision: 0,
        load: 0,
        selected: -1,
        hovered: -1,
        dismiss: -1,
        child_parent: -1,
        present: -1,
        level: -1,
        wake: -2.,
        row: -1,
        action: 0,
        selects: false,
        reveals: false,
        hovers: false,
        cleared: false,
        opens: false,
        swallow: false,
        interacted: false,
        consume_token: false,
        routed: false,
    };

    fn changed(stack: &MenuStack, change: Change) -> Self {
        Self {
            revision: stack.revision(),
            selected: output(change.selected.flatten()),
            selects: change.selected.is_some(),
            reveals: change.reveal,
            hovered: output(change.hovered.flatten()),
            hovers: change.hovered.is_some(),
            wake: stack.wake(now()).unwrap_or(-1.),
            dismiss: output(change.dismiss),
            cleared: change.parent_cleared,
            ..Self::NONE
        }
    }
}

fn index(row: isize) -> Option<usize> {
    row.try_into().ok()
}

fn output(row: Option<usize>) -> isize {
    row.map_or(-1, |row| row as isize)
}

fn texts<'a>(text: &mut &'a str, length: u32) -> Option<&'a str> {
    let (value, rest) = text.split_at_checked(length as usize)?;
    *text = rest;
    Some(value)
}

fn on(id: u64, work: impl FnOnce(&mut MenuStack) -> Step) -> Step {
    with::<Mutex<MenuStack>, _>(id, |stack| {
        work(&mut stack.lock().unwrap_or_else(PoisonError::into_inner))
    })
    .unwrap_or(Step::NONE)
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Opening {
    pub parent: isize,
    pub submenus: bool,
    pub from: bool,
    pub x: f64,
    pub y: f64,
    pub keyboard: bool,
}

fn rows(id: u64, level: usize, opening: Opening, rows: &[RowText], mut text: &str) -> Step {
    let mut parent_shortcuts = 0;
    let rows = rows
        .iter()
        .map(|r| {
            let title = texts(&mut text, r.title)?;
            let equivalent = texts(&mut text, r.equivalent)?;
            if id == 0 && !equivalent.is_empty() {
                parent_shortcuts |= Equivalent::named(equivalent) as u8;
            }
            Some(Row {
                title: title.to_owned(),
                searchable: String::new(),
                equivalent: equivalent.to_owned(),
                id: r.id,
                source: r.source,
                flags: r.flags,
            })
        })
        .collect::<Option<Vec<_>>>();
    let Some(rows) = rows else {
        return Step::NONE;
    };
    let kept = if with::<Mutex<MenuStack>, _>(id, |_| ()).is_some() {
        None
    } else {
        Some(keep(
            |_| 0,
            || Some(Mutex::new(MenuStack::new(opening.submenus))),
        ))
    };
    let id = kept.as_ref().map_or(id, |answer| answer.id);
    let mut step = on(id, |stack| {
        if kept.is_some() {
            stack.parent_shortcuts = parent_shortcuts;
        }
        let change = stack.rows(
            level,
            rows,
            index(opening.parent),
            opening.from.then_some(Point {
                x: opening.x,
                y: opening.y,
            }),
            opening.keyboard,
            now(),
        );
        Step {
            child_parent: output(change.child_parent),
            present: output(change.present),
            ..Step::changed(stack, change.change)
        }
    });
    if let Some(kept) = kept {
        step.stack = kept;
    }
    step
}

fn select(id: u64, level: usize, row: isize, reveals: bool) -> Step {
    on(id, |stack| {
        let change = stack.light(level, index(row), reveals);
        Step::changed(stack, change)
    })
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct PointerEvent {
    pub page: u64,
    pub x: f64,
    pub y: f64,
    pub screen_x: f64,
    pub screen_y: f64,
    pub submenu: ControlRect,
    pub handles: bool,
    pub rested: bool,
}

fn pointer(id: u64, level: usize, event: PointerEvent) -> Step {
    on(id, |stack| {
        let hit = menu::live_rows(event.page, stack.flags(level), event.x, event.y, true);
        let change = stack.pointer(
            level,
            Pointer {
                rows: Rows {
                    hovered: index(hit.hovered),
                    highlighted: index(hit.highlighted),
                },
                at: Point {
                    x: event.screen_x,
                    y: event.screen_y,
                },
                submenu: Frame {
                    x: event.submenu.x,
                    y: event.submenu.y,
                    width: event.submenu.width,
                    height: event.submenu.height,
                },
                handles_hover: event.handles,
                rested: event.rested,
            },
            now(),
        );
        Step::changed(stack, change.change)
    })
}

/// Where the pointer is on the page of one level.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct PointerSpot {
    page: u64,
    x: f64,
    y: f64,
    inside: bool,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Exit {
    pub handles: bool,
    pub leaves: bool,
    pub inside: bool,
}

fn exited(id: u64, level: usize, exit: Exit) -> Step {
    on(id, |stack| {
        if exit.leaves {
            stack.check_hover(exit.inside, now());
        }
        let change = stack.exited(level, exit.handles, now());
        Step::changed(stack, change)
    })
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Seen {
    pub code: u32,
    pub context: menu::Context,
    pub interacted: bool,
}

fn route(id: u64, seen: Seen) -> Step {
    let (known, inside) = (seen.context.hover_known, seen.context.hover_inside);
    let route = menu::route(seen.code, seen.context, seen.interacted);
    Step {
        action: route.action as u8,
        swallow: route.swallow,
        interacted: route.interacted,
        consume_token: route.consume_token,
        wake: if route.action == menu::CHECK_HOVER && known {
            check_hover(id, inside)
        } else {
            -2.
        },
        ..Step::NONE
    }
}

/// A key the monitor saw is routed and handled in one go: `routed` says that it reached
/// the menu, `swallow` that nothing else gets it even when the menu does not take it. A
/// key handed over without the monitor has no code and nothing to route.
fn seen_key(id: u64, seen: Seen, stroke: Stroke, text: &str) -> Step {
    if seen.code == 0 {
        return key(id, stroke, text);
    }
    let route = menu::route(seen.code, seen.context, seen.interacted);
    if route.action != menu::KEY {
        return Step::NONE;
    }
    Step {
        routed: true,
        swallow: route.swallow,
        ..key(id, stroke, text)
    }
}

fn check_hover(id: u64, inside: bool) -> f64 {
    with::<Mutex<MenuStack>, _>(id, |stack| {
        let mut stack = stack.lock().unwrap_or_else(PoisonError::into_inner);
        stack.check_hover(inside, now());
        stack.wake(now()).unwrap_or(-1.)
    })
    .unwrap_or(-2.)
}

fn shortcut(stack: &mut MenuStack, level: usize, key: &str) -> Step {
    let Some(row) = stack.equivalent(level, key) else {
        return Step { action: TAKEN, ..Step::changed(stack, Change::default()) };
    };
    let change = stack.light(level, Some(row), true);
    Step {
        action: EQUIVALENT,
        row: row as isize,
        opens: stack.shortcut(level, row, now()),
        ..Step::changed(stack, change)
    }
}

fn lead(stack: &MenuStack, level: usize, row: usize, path: &mut [usize]) {
    for (to, from) in path.iter_mut().zip(stack.path(level, row)) {
        *to = from;
    }
}

/// What a press or Return on a row does: 1 picks it, 2 and 3 open its submenu for the
/// pointer or the keys. `path` gets one row per level down to this one.
fn activate(id: u64, level: usize, row: usize, mouse: bool, path: &mut [usize]) -> Step {
    on(id, |stack| {
        lead(stack, level, row, path);
        Step {
            action: match stack.activate(level, row, mouse) {
                Activation::Ignore => 0,
                Activation::Pick => 1,
                Activation::Submenu(Focus::Pointer) => 2,
                Activation::Submenu(Focus::Keyboard) => 3,
            },
            ..Step::NONE
        }
    })
}

fn due(id: u64, spots: &[PointerSpot], path: &mut [usize]) -> Step {
    on(id, |stack| {
        let due = stack.due(now(), |level, flags| {
            spots.get(level).map_or_else(Spot::default, |s| Spot {
                row: index(menu::live_rows(s.page, flags.iter().copied(), s.x, s.y, false).hovered),
                inside: s.inside,
            })
        });
        let change = match due {
            Due::Cancel(change) => change,
            _ => Change::default(),
        };
        if let Due::Hover { level, row } = due {
            lead(stack, level, row, path);
        }
        let (action, level, row) = match due {
            Due::Nothing | Due::Cancel(_) => (PASS, -1, -1),
            Due::Open { level, row } => (OPEN, level as isize, row as isize),
            Due::Rest { level } => (REST, level as isize, -1),
            Due::Hover { level, row } => (HOVER, level as isize, row as isize),
            Due::Close => (CLOSE, -1, -1),
            Due::Shortcut { level, row } => (SHORTCUT_DUE, level as isize, row as isize),
        };
        Step {
            action,
            level,
            row,
            ..Step::changed(stack, change)
        }
    })
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Stroke {
    pub time: f64,
    pub modifiers: u32,
    pub code: u16,
    pub rtl: bool,
    pub repeated: bool,
    pub priority: bool,
    pub down: bool,
}

fn key(id: u64, stroke: Stroke, text: &str) -> Step {
    let name = input_keys::navigation(stroke.code).unwrap_or_default();
    let equivalent = Equivalent::pressed(stroke.code, text, stroke.modifiers);
    on(id, |stack| {
        if stroke.priority && !stack.takes_priority(stroke.code, stroke.modifiers, equivalent) {
            return Step::NONE;
        }
        let change = stack.key(
            &UnicodeMenuText,
            MenuKey {
                name,
                characters: text,
                flags: stroke.modifiers,
                repeat: stroke.repeated,
                return_flags: stroke.down.then_some(stroke.modifiers),
                shortcut: (equivalent != Equivalent::None).then(|| equivalent.label()),
            },
            stroke.rtl,
            stroke.time,
        );
        let (action, row) = match change.action {
            KeyAction::Pass => (PASS, -1),
            KeyAction::Consume | KeyAction::Back | KeyAction::Search => (TAKEN, -1),
            KeyAction::Close => (CLOSE, -1),
            KeyAction::Activate(row) => (PICK, row as isize),
            KeyAction::Shortcut => return Step {
                routed: stroke.priority,
                ..shortcut(stack, stack.count() - 1, equivalent.label())
            },
            KeyAction::Select => (SELECTED, -1),
        };
        Step {
            action,
            row,
            routed: stroke.priority,
            ..Step::changed(stack, change.change)
        }
    })
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Child {
    pub empty: bool,
    pub can_load: bool,
    pub keyboard: bool,
}

fn child(id: u64, level: usize, row: isize, child: Child) -> Step {
    let Some(row) = index(row) else {
        return Step::NONE;
    };
    on(id, |stack| {
        let change = stack.child(level, row, child.empty, child.can_load, child.keyboard);
        Step {
            action: u8::from(change.wanted),
            opens: change.open,
            load: change.load.unwrap_or(0),
            ..Step::changed(stack, change.change)
        }
    })
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Arrival {
    pub request: u64,
    pub under: isize,
    pub nonempty: bool,
    pub same_source: bool,
    pub has_source: bool,
}

fn loaded(id: u64, level: usize, row: isize, arrival: Arrival) -> Step {
    let Some(row) = index(row) else {
        return Step::NONE;
    };
    on(id, |stack| {
        let answer = stack.loaded(
            level,
            row,
            Loaded {
                request: arrival.request,
                nonempty: arrival.nonempty,
                same_source: arrival.same_source,
                has_source: arrival.has_source,
                under: index(arrival.under),
            },
        );
        Step {
            opens: answer.is_some(),
            action: match answer.flatten() {
                None => 0,
                Some(Focus::Pointer) => 1,
                Some(Focus::Keyboard) => 2,
            },
            ..Step::changed(stack, Change::default())
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{atomic::{AtomicBool, Ordering}, mpsc};

    const ENABLED: u8 = 4;
    const SUBMENU: u8 = 8;

    fn send(stack: u64, event_: Event, rows: &[RowText], text: &str) -> Step {
        event(stack, &event_, rows, &[], text, &mut [0; 4])
    }

    fn of(kind: isize) -> Event {
        Event {
            kind,
            row: -1,
            opening: Opening { parent: -1, ..Opening::default() },
            arrival: Arrival { under: -1, ..Arrival::default() },
            ..Event::default()
        }
    }

    fn row(title: &str, equivalent: &str, flags: u8, id: u64) -> RowText {
        let length = |s: &str| s.len() as u32;
        RowText { id, source: 0, title: length(title), equivalent: length(equivalent), flags }
    }

    fn open(rows: &[RowText], text: &str) -> u64 {
        send(0, Event { opening: Opening { parent: -1, submenus: true, ..Opening::default() }, ..of(ROWS) }, rows, text).stack.id
    }

    fn two() -> u64 {
        open(&[row("Alpha", "", ENABLED, 1), row("Beta", "", ENABLED, 2)], "AlphaBeta")
    }

    fn key(name: &str, characters: &str, repeated: bool) -> (Event, String) {
        let stroke = Stroke {
            code: if name == "return" { 36 } else { input_keys::code(name).unwrap_or(0) },
            repeated,
            down: true,
            time: 1.,
            ..Stroke::default()
        };
        let stroke = Event { stroke, ..of(KEY) };
        (stroke, characters.to_owned())
    }

    fn press(stack: u64, name: &str, characters: &str, repeated: bool) -> Step {
        let (stroke, text) = key(name, characters, repeated);
        send(stack, stroke, &[], &text)
    }

    #[test]
    fn rows_that_arrive_for_a_row_that_went_open_nothing() {
        let stack = open(&[row("Move", "", ENABLED | SUBMENU, 1)], "Move");
        let load = send(stack, Event { row: 0, child: Child { can_load: true, empty: true, keyboard: false }, ..of(CHILD) }, &[], "").load;
        assert!(load != 0);
        send(stack, of(ROWS), &[row("Mute", "", ENABLED, 2)], "Mute");
        let late = send(stack, Event { row: 0, arrival: Arrival { request: load, under: -1, nonempty: true, ..Arrival::default() }, ..of(LOADED) }, &[], "");
        assert!(!late.opens && late.action == 0);
        assert!(crate::free(stack));
    }

    #[test]
    fn a_keyboard_opened_topic_list_keeps_keyboard_focus_under_a_still_pointer() {
        for (keyboard, under, expected) in [(true, 0, 0), (true, -1, 0), (false, 0, -1)] {
            let stack = open(&[row("Forum", "", ENABLED | SUBMENU, 0)], "ForumForum");
            if keyboard {
                assert_eq!(press(stack, "down", "", false).selected, 0);
                assert_eq!(press(stack, "return", "", false).action, PICK);
            }
            let request = || send(stack, Event {
                row: 0, child: Child { can_load: true, empty: true, keyboard }, ..of(CHILD)
            }, &[], "").load;
            let load = request();
            assert_ne!(load, 0);
            assert_eq!(request(), 0);
            let ready = || send(stack, Event {
                row: 0, arrival: Arrival { request: load, under, nonempty: true, same_source: true, ..Arrival::default() }, ..of(LOADED)
            }, &[], "");
            let answer = ready();
            assert!(answer.opens && answer.action != 0);
            assert!(!ready().opens);
            let opening = Opening { parent: 0, keyboard: answer.action == 2, ..Opening::default() };
            send(stack, Event { level: 1, opening, ..of(ROWS) }, &[row("News", "", ENABLED, 0)], "NewsNews");
            assert_eq!(send(stack, Event { level: 1, ..of(STATE) }, &[], "").selected, expected);
            assert!(crate::free(stack));
        }
    }

    #[test]
    fn return_follows_a_reader_who_moves_when_another_reader_reacts() {
        let stack = open(&[row("Seen", "", ENABLED | SUBMENU, 1)], "Seen");
        let readers = |names: [&str; 2]| {
            let rows = names.map(|name| row(name, "", ENABLED, 0));
            let text = names.concat();
            send(stack, Event { level: 1, opening: Opening { parent: 0, ..Opening::default() }, ..of(ROWS) }, &rows, &text);
        };
        readers(["Alice", "Bob"]);
        assert_eq!(press(stack, "down", "", false).selected, 0);
        for (names, expected) in [(["Bob", "Alice"], 1), (["Bob", "Alice"], 1), (["Alice", "Bob"], 0)] {
            readers(names);
            assert_eq!(press(stack, "return", "", false).row, expected);
        }
        readers(["Bob", "Carol"]);
        assert_eq!(press(stack, "return", "", false).action, TAKEN);
        assert!(crate::free(stack));
    }

    #[test]
    fn a_moderators_open_menu_follows_the_reactor_even_when_names_match() {
        let reactor = |source| RowText { source, ..row("Alex", "", ENABLED | SUBMENU, 0) };
        let names = "AlexAlexAlexAlex";
        let stack = open(&[reactor(1), reactor(2)], names);
        assert_eq!(press(stack, "down", "", false).selected, 0);
        let child = Event { level: 1, opening: Opening { parent: 0, ..Opening::default() }, ..of(ROWS) };
        send(stack, child, &[row("Profile", "", ENABLED, 0)], "ProfileProfile");
        for (sources, expected) in [([1, 2], 0), ([2, 1], 1), ([2, 1], 1), ([1, 2], 0)] {
            let update = send(stack, of(ROWS), &sources.map(reactor), names);
            assert_eq!((update.dismiss, update.child_parent), (-1, expected));
            assert_eq!(send(stack, of(STATE), &[], "").selected, expected);
        }
        let gone = send(stack, of(ROWS), &[reactor(2)], "AlexAlex");
        assert_eq!(gone.dismiss, 1);
        assert_eq!(press(stack, "return", "", false).action, TAKEN);
        assert!(crate::free(stack));
    }

    #[test]
    fn a_pick_on_a_level_that_closed_is_ignored() {
        let stack = two();
        let pick = send(stack, Event { level: 1, row: 0, mouse: true, ..of(ACTIVATE) }, &[], "");
        assert_eq!(pick.action, 0);
        assert!(crate::free(stack));
    }

    #[test]
    fn a_key_after_the_menu_closed_is_not_taken() {
        let stack = two();
        assert!(crate::free(stack));
        let step = press(stack, "down", "", false);
        assert_eq!((step.action, step.selects, step.wake), (0, false, -2.));
    }

    #[test]
    fn a_pick_the_owner_refuses_leaves_the_menu_as_it_was() {
        let stack = two();
        press(stack, "down", "", false);
        let pick = Event { row: 0, mouse: true, ..of(ACTIVATE) };
        let first = send(stack, pick, &[], "");
        let again = send(stack, pick, &[], "");
        assert_eq!((first.action, again.action, again.selects), (1, 1, false));
        assert_eq!(press(stack, "return", "", false).row, 0);
        assert!(crate::free(stack));
    }

    #[test]
    fn outside_press_continues_after_the_menu_is_gone() {
        for (same_button, drag, up, expected) in [
            (false, false, true, (false, false)),
            (true, true, false, (true, false)),
            (true, false, true, (true, true)),
            (true, false, false, (false, true)),
        ] {
            let outside = Outside { same_button, drag, up };
            let step = send(0, Event { outside, ..of(OUTSIDE) }, &[], "");
            assert_eq!((step.swallow, step.cleared), expected);
        }
    }

    #[test]
    fn a_right_drag_released_on_the_menu_picks_and_a_control_click_is_a_click() {
        let context = menu::Context::inside(5., 1.);
        let released = send(0, Event { seen: Seen { code: 4, context, interacted: false }, ..of(ROUTE) }, &[], "");
        assert_eq!((released.action, released.interacted), (8, true));
        let pressed = send(0, Event { seen: Seen { code: 0, context: menu::Context::inside(0., 0.), interacted: false }, ..of(ROUTE) }, &[], "");
        assert_eq!(pressed.action, 0);
    }

    #[test]
    fn a_routed_key_is_handled_in_the_same_answer() {
        let stack = two();
        let (mut stroke, text) = key("down", "", false);
        stroke.seen = Seen { code: 65536 + 125, context: menu::Context::parent(true), interacted: false };
        let taken = send(stack, stroke, &[], &text);
        assert_eq!((taken.routed, taken.swallow, taken.action, taken.selected), (true, true, SELECTED, 0));
        // The route asks for no deadline of its own, so the one of the key stands.
        assert_eq!(taken.wake, -1.);
        stroke.seen.context = menu::Context::default();
        let passed = send(stack, stroke, &[], &text);
        assert_eq!((passed.routed, passed.action, passed.selects, passed.wake), (false, PASS, false, -2.));
        assert!(crate::free(stack));
    }

    #[test]
    fn a_letter_selects_the_row_that_starts_with_it() {
        let stack = two();
        let step = press(stack, "", "b", false);
        assert_eq!((step.action, step.selected), (6, 1));
        assert!(crate::free(stack));
    }

    #[test]
    fn typing_a_topic_name_one_key_at_a_time_picks_the_same_topic_as_one_text_event() {
        let choose = |topic: &str, keys: &[&str]| {
            let rows = [row("QA", "", ENABLED, 1), row(topic, "", ENABLED, 2)];
            let stack = open(&rows, &format!("QA{topic}"));
            for key in keys {
                press(stack, "", key, false);
            }
            let picked = press(stack, "return", "", false).row;
            assert!(crate::free(stack));
            picked
        };
        for mark in ["&", "/", "_", "+", "-"] {
            let topic = format!("Q{mark}A");
            assert_eq!(choose(&topic, &[&topic]), 1);
            assert_eq!(choose(&topic, &["Q", mark, "A"]), 1, "{topic}");
            assert_eq!(choose(&topic, &["Q", mark, mark, "A"]), 1);
            assert_eq!(choose(&topic, &[mark, "Q", "A"]), 0);
        }
        assert_eq!(choose("Quiz", &["Q", "&", "A"]), 0);
    }

    #[test]
    fn command_shortcuts_need_only_command_and_fall_back_to_key_position() {
        use loom_runtime::controls::keyboard::{COMMAND, CONTROL, OPTION, SHIFT};
        let caps_lock = 1 << 16;
        for (code, typed, label) in [(1, "s", "⌘S"), (8, "c", "⌘C"), (14, "e", "⌘E"), (15, "r", "⌘R")] {
            let key = |text, flags| Equivalent::pressed(code, text, flags).label();
            assert_eq!(key(typed, COMMAND), label);
            assert_eq!(key("с", COMMAND | caps_lock), label);
            assert_eq!(key("\r", COMMAND | caps_lock), label);
            assert_eq!(key(typed, 0), "");
            for extra in [SHIFT, CONTROL, OPTION] {
                assert_eq!(key(typed, COMMAND | extra), "");
                assert_eq!(key("\r", COMMAND | extra), "");
            }
        }
        assert_eq!(Equivalent::pressed(1, "C", COMMAND), Equivalent::CmdC);
        assert_eq!(Equivalent::pressed(8, "cc", COMMAND), Equivalent::None);
        assert_eq!(Equivalent::pressed(8, "/", COMMAND), Equivalent::None);
    }

    #[test]
    fn the_parent_yields_only_escape_tab_and_the_opening_menu_shortcuts() {
        use loom_runtime::controls::keyboard::{COMMAND, CONTROL, SHIFT};
        let stack = open(&[row("Reply", "⌘R", ENABLED, 1)], "Reply⌘R");
        let priority = |code, modifiers, text| {
            let stroke = Stroke { code, modifiers, priority: true, down: true, ..Stroke::default() };
            send(stack, Event { stroke, ..of(KEY) }, &[], text)
        };
        assert!(!priority(48, CONTROL, "\t").routed);
        assert!(priority(48, 0, "\t").routed);
        assert!(priority(48, SHIFT, "\t").routed);
        assert!(!priority(125, COMMAND, "").routed);
        assert!(!priority(8, COMMAND, "c").routed);
        assert!(!priority(15, COMMAND | SHIFT, "R").routed);
        let reply = priority(15, COMMAND, "r");
        assert_eq!((reply.routed, reply.action, reply.selected), (true, EQUIVALENT, 0));
        send(stack, of(ROWS), &[row("Copy", "⌘C", ENABLED, 1)], "Copy⌘C");
        assert!(!priority(8, COMMAND, "c").routed);
        assert!(priority(15, COMMAND, "r").routed);
        let escape = priority(53, 0, "");
        assert_eq!((escape.routed, escape.action), (true, CLOSE));
        assert!(crate::free(stack));
        assert!(!priority(53, 0, "").routed);
    }

    #[test]
    fn a_key_equivalent_runs_the_last_matching_row() {
        let entries = [row("Copy", "⌘C", ENABLED, 0), row("Copy link", "⌘C", ENABLED, 0)];
        let stack = open(&entries, "Copy⌘CCopy link⌘C");
        send(stack, of(SHORTCUT), &[], "⌘C");
        assert_eq!(send(stack, of(STATE), &[], "").selected, 1);
        let stroke = Stroke {
            code: 8,
            modifiers: loom_runtime::controls::keyboard::COMMAND,
            down: true,
            ..Stroke::default()
        };
        assert_eq!(send(stack, Event { stroke, ..of(KEY) }, &[], "c").action, EQUIVALENT);
        assert_eq!(send(stack, of(STATE), &[], "").selected, 1);
        assert!(crate::free(stack));
    }

    #[test]
    fn the_shortcut_lights_the_last_enabled_match_and_starts_one_deadline() {
        let rows = [row("A", "⌘C", ENABLED, 1), row("B", "⌘C", ENABLED, 2), row("C", "⌘C", 0, 3)];
        let stack = open(&rows, "A⌘CB⌘CC⌘C");
        let event = Event { stroke: Stroke { code: 8, modifiers: loom_runtime::controls::keyboard::COMMAND, ..Stroke::default() }, ..of(KEY) };
        let first = send(stack, event, &[], "c");
        assert_eq!((first.action, first.selected, first.opens), (EQUIVALENT, 1, true));
        let second = send(stack, of(SHORTCUT), &[], "⌘C");
        assert_eq!((second.row, second.opens), (1, false));
        assert!(crate::free(stack));
    }

    #[test]
    fn search_uses_the_title_and_return_uses_the_native_flags() {
        use loom_runtime::controls::keyboard::{COMMAND, SHIFT};
        let stack = open(&[row("🔕Mute", "", ENABLED, 1), row("Send", "⇧⌘↩", ENABLED, 2)], "🔕MuteSend⇧⌘↩");
        assert_eq!(press(stack, "", "m", false).selected, 0);
        for code in [36, 76] {
            let mut event = of(KEY);
            event.stroke.code = code;
            event.stroke.modifiers = COMMAND | SHIFT | (1 << 16) | (1 << 21);
            assert_eq!(send(stack, event, &[], "").action, TAKEN);
            event.stroke.down = true;
            assert_eq!(send(stack, event, &[], "").row, 1);
        }
        assert!(crate::free(stack));
    }

    #[test]
    fn the_rows_that_are_lit_are_read_from_the_stack() {
        let stack = two();
        press(stack, "down", "", false);
        let state = send(stack, of(STATE), &[], "");
        assert_eq!((state.selected, state.hovered, state.selects), (0, -1, false));
        assert_eq!(send(stack, Event { level: 1, ..of(STATE) }, &[], "").selected, -1);
        assert!(crate::free(stack));
    }

    #[test]
    fn a_held_space_picks_nothing() {
        let stack = two();
        press(stack, "down", "", false);
        for repeated in [false, true] {
            assert_eq!(press(stack, "space", " ", repeated).action, 6);
        }
        assert!(crate::free(stack));
    }

    #[test]
    fn a_held_return_picks_nothing_until_it_is_pressed_again() {
        let stack = two();
        press(stack, "down", "", false);
        assert_eq!(press(stack, "return", "", true).action, 6);
        assert_eq!(press(stack, "return", "", false).action, 8);
        assert!(crate::free(stack));
        let stack = open(&[row("Send", "↩", ENABLED, 1)], "Send↩");
        assert_eq!(press(stack, "return", "", true).action, 6);
        assert_eq!(press(stack, "return", "", false).action, 8);
        assert!(crate::free(stack));
    }

    #[test]
    fn menu_hits_follow_selectable_entry_order_and_highlight_insets() {
        use crate::{Input::{Int, List, Null, Text}, command_page, with_page};
        let page = crate::page::motion_tests::test_page(r#"
            ZStack(alignment: .topLeading) {
                VStack { Rect().frame(width: 15, height: 15).offset(x: 24, y: 8).id("menu.2") }
                Rect().frame(width: 15, height: 15).offset(x: 0, y: 12).id("menu.2")
                Rect().frame(width: 15, height: 15).offset(x: 6, y: 12).id("menu.3")
                Rect().frame(width: 22, height: 15).offset(x: 11, y: 9).id("menu.1")
                Rect().frame(width: 20, height: 12).id("menu.0")
                Rect().frame(width: 12, height: 5).offset(x: 38, y: 3).id("menu.4")
                Rect().frame(width: 12, height: 12).offset(x: 38, y: 12).id("menu.05")
            }.fillWidth().fillHeight()
        "#);
        let surface = [Int(60), Int(40), Int(0), Int(1), Int(1), Int(0), Null, Int(0)];
        command_page(page, &[Text("render"), List(&surface), List(&[])]).unwrap();
        let entries = [
            row("Root", "", ENABLED, 0), row("Disabled", "", 0, 1), row("First", "", ENABLED, 2),
            row("Inert", "", ENABLED | 2, 3), row("", "", ENABLED | 1, 4), row("Missing", "", ENABLED, 5),
        ];
        let stack = open(&entries, "RootDisabledFirstInertMissing");
        let frames = with_page(page, |page| {
            entries.map(|entry| {
                let id = page.named_instance(&format!("menu.{}", entry.id))?;
                let frame = page.inspected_frame(id).unwrap();
                Some([frame.x, frame.y, frame.width, frame.height])
            })
        }).unwrap();
        assert_eq!(frames, [
            Some([0., 0., 20., 12.]), Some([11., 9., 22., 15.]), Some([24., 8., 15., 15.]),
            Some([6., 12., 15., 15.]), Some([38., 3., 12., 5.]), None,
        ]);
        for y in 0..=28 {
            for x in 0..=50 {
                let (x, y) = (f64::from(x), f64::from(y));
                let expected = |dx, dy| [0, 1, 2, 5].into_iter().find(|&i| {
                    frames[i].is_some_and(|[left, top, w, h]| {
                        (left + dx..left + w - dx).contains(&x) && (top + dy..top + h - dy).contains(&y)
                    })
                });
                for handles in [true, false] {
                    let pointer = PointerEvent { page, x, y, handles, ..Default::default() };
                    let step = send(stack, Event { pointer, ..of(HIT) }, &[], "");
                    assert_eq!(index(step.hovered), expected(0., 0.), "hover at {x}, {y}");
                    assert_eq!(index(step.selected), if handles { expected(5., 1.) } else { None }, "highlight at {x}, {y}");
                }
            }
        }
        assert!(crate::free(stack) && crate::free(page));
    }

    #[test]
    fn menu_hits_follow_the_current_fit_alternative() {
        use crate::{Input::{Int, List, Null, Text}, command_page};
        let page = crate::page::motion_tests::test_page(r#"
            ViewThatFits {
                VStack { Rect().frame(width: 20, height: 20).offset(x: 30, y: 0).id("menu.0") }.frame(width: 50, height: 20, alignment: .topLeading)
                VStack { Rect().frame(width: 20, height: 20).id("menu.0") }
            }
        "#);
        let stack = open(&[row("Item", "", ENABLED, 0)], "Item");
        for (width, expected) in [(50, None), (20, Some(0)), (50, None)] {
            let surface = [Int(width), Int(20), Int(0), Int(1), Int(1), Int(0), Null, Int(0)];
            command_page(page, &[Text("render"), List(&surface), List(&[])]).unwrap();
            crate::with_page(page, |page| {
                let layout = page.snapshot().unwrap().layout;
                let root = layout.element(0).unwrap();
                assert_eq!(layout.layout.tree.n(root).kind, loom_runtime::layout::tree::Kind::Fits);
            }).unwrap();
            let pointer = PointerEvent { page, x: 10., y: 10., ..Default::default() };
            assert_eq!(index(send(stack, Event { pointer, ..of(HIT) }, &[], "").hovered), expected);
        }
        assert!(crate::free(stack) && crate::free(page));
    }

    #[test]
    fn menu_hits_after_opening_over_a_button_below_it_or_on_padding() {
        use crate::{Input::{Int, List, Null, Text}, command_page};
        let page = crate::page::motion_tests::test_page(r#"VStack(spacing: 0) { for i in [0, 1, 2] { Rect().frame(width: 40, height: 20).id("menu.\(i)") } }"#);
        let surface = [Int(40), Int(60), Int(0), Int(1), Int(1), Int(0), Null, Int(0)];
        command_page(page, &[Text("render"), List(&surface), List(&[])]).unwrap();
        let entries = [row("0", "", ENABLED, 0), row("1", "", ENABLED, 1), row("2", "", ENABLED, 2)];
        for (opened, covered, path, expected) in [
            (0, true, &[0, 0][..], false), (0, true, &[-1], false), (0, true, &[1, 2], true),
            (0, true, &[-1, 0], true), (-1, false, &[2], true), (-1, false, &[-1], false),
            (-1, true, &[-1, 0, 0], false), (-1, true, &[0, 2], true), (-1, true, &[0, 2, 0], true),
        ] {
            let stack = open(&entries, "012");
            let at = |row: i32| PointerEvent { page, x: 10., y: f64::from(row * 20 + 10), ..Default::default() };
            send(stack, Event { pointer: at(opened), covered, ..of(PRESS) }, &[], "");
            let mut picked = false;
            for &row in path {
                picked = send(stack, Event { pointer: at(row), ..of(DRAG) }, &[], "").hovered >= 0;
            }
            assert_eq!(picked, expected, "opened {opened}, covered {covered}, path {path:?}");
            assert!(crate::free(stack));
        }
        assert!(crate::free(page));
    }

    #[test]
    fn a_pointer_over_a_menu_never_waits_for_a_thread_that_keeps_and_frees() {
        let page = crate::page::motion_tests::test_page(
            r#"ZStack { Rect().frame(width: 80, height: 80).id("menu.0") }"#,
        );
        let opening = Event { opening: Opening { parent: -1, ..Opening::default() }, ..Event::default() };
        let row = RowText { id: 1, source: 0, title: 0, equivalent: 0, flags: 4 };
        let stack = event(0, &opening, &[row], &[], "", &mut []).stack.id;
        let submenu = ControlRect { x: 0., y: 0., width: 0., height: 0. };
        let at = |x| Event {
            kind: POINTER,
            pointer: PointerEvent { page, x, y: 660., screen_x: x, screen_y: 660., submenu, handles: false, rested: true },
            ..Event::default()
        };
        let (done, waited) = mpsc::channel();
        let ends = AtomicBool::new(false);
        std::thread::scope(|scope| {
            for _ in 0..2 {
                scope.spawn(|| while !ends.load(Ordering::Relaxed) {
                    assert!(crate::free(crate::bytes(|| Some(vec![1])).id));
                });
            }
            scope.spawn(move || {
                // A thread that hangs here holds the registry, and every other test would wait for it.
                if waited.recv_timeout(std::time::Duration::from_secs(60)) == Err(mpsc::RecvTimeoutError::Timeout) {
                    eprintln!("the pointer of a menu waits for a thread that keeps an object");
                    std::process::exit(101);
                }
            });
            let mut hovered = 0;
            for turn in 0..20_000 {
                let step = event(stack, &at(if turn % 2 == 0 { 210. } else { 10. }), &[], &[], "", &mut []);
                hovered += usize::from(step.hovers && step.hovered == 0);
            }
            ends.store(true, Ordering::Relaxed);
            done.send(()).unwrap();
            assert_eq!(hovered, 10_000);
        });
        assert!(crate::free(stack) && crate::free(page));
    }
}
