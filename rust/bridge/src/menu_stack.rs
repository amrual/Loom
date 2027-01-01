use crate::menu;
use crate::scroll::ControlRect;
use crate::{FAILED_ANSWER, LoomBridgeAnswer, keep, with};
use loom_runtime::controls::{
    Point,
    keyboard::{COMMAND, CONTROL, OPTION, SHIFT},
    menu::{MenuKey, UnicodeMenuText},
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
    searchable: u32,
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

/// One thing that happened to an open menu; a kind reads only its own part.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Event {
    pub kind: isize,
    pub level: usize,
    pub row: isize,
    pub reveals: bool,
    pub mouse: bool,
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
        SHORTCUT => index(row).map_or(Step::NONE, |row| shortcut(id, level, row)),
        KEY => seen_key(id, event.seen, event.stroke, text),
        CHILD => child(id, level, row, event.child),
        LOADED => loaded(id, level, row, event.arrival),
        ROUTE => route(id, event.seen),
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
    let rows = rows
        .iter()
        .map(|r| {
            Some(Row {
                title: texts(&mut text, r.title)?.to_owned(),
                searchable: texts(&mut text, r.searchable)?.to_owned(),
                equivalent: texts(&mut text, r.equivalent)?.to_owned(),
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
        let flags = stack.flags(level).collect::<Vec<_>>();
        let hit = menu::live_rows(event.page, &flags, event.x, event.y, true);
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

fn shortcut(id: u64, level: usize, row: usize) -> Step {
    on(id, |stack| {
        let waits = stack.shortcut(level, row, now());
        Step {
            opens: waits,
            ..Step::changed(stack, Change::default())
        }
    })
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
                row: index(menu::live_rows(s.page, flags, s.x, s.y, false).hovered),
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
    pub name: u32,
    pub characters: u32,
    pub prefix: u32,
    pub rtl: bool,
    pub with_command: bool,
    pub repeated: bool,
    pub shortcut: bool,
    pub enter: bool,
}

fn key(id: u64, stroke: Stroke, mut text: &str) -> Step {
    let (Some(name), Some(characters), Some(prefix)) = (
        texts(&mut text, stroke.name),
        texts(&mut text, stroke.characters),
        texts(&mut text, stroke.prefix),
    ) else {
        return Step::NONE;
    };
    let modifiers = prefix.chars().fold(0, |flags, c| {
        flags
            | match c {
                '⌃' => CONTROL,
                '⌥' => OPTION,
                '⇧' => SHIFT,
                '⌘' => COMMAND,
                _ => 0,
            }
    });
    on(id, |stack| {
        let change = stack.key(
            &UnicodeMenuText,
            MenuKey {
                name,
                characters,
                flags: if stroke.with_command { COMMAND } else { 0 },
                repeat: stroke.repeated,
                return_flags: stroke.enter.then_some(modifiers),
                shortcut: stroke.shortcut.then_some(""),
            },
            stroke.rtl,
            stroke.time,
        );
        let (action, row) = match change.action {
            KeyAction::Pass => (PASS, -1),
            KeyAction::Consume | KeyAction::Back | KeyAction::Search => (TAKEN, -1),
            KeyAction::Close => (CLOSE, -1),
            KeyAction::Activate(row) => (PICK, row as isize),
            KeyAction::Shortcut => (EQUIVALENT, -1),
            KeyAction::Select => (SELECTED, -1),
        };
        Step {
            action,
            row,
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
        RowText { id, source: 0, title: length(title), searchable: length(title), equivalent: length(equivalent), flags }
    }

    fn open(rows: &[RowText], text: &str) -> u64 {
        send(0, Event { opening: Opening { parent: -1, submenus: true, ..Opening::default() }, ..of(ROWS) }, rows, text).stack.id
    }

    fn two() -> u64 {
        open(&[row("Alpha", "", ENABLED, 1), row("Beta", "", ENABLED, 2)], "AlphaAlphaBetaBeta")
    }

    fn key(name: &str, characters: &str, repeated: bool) -> (Event, String) {
        let stroke = Stroke {
            name: name.len() as u32,
            characters: characters.len() as u32,
            repeated,
            enter: name == "return",
            time: 1.,
            ..Stroke::default()
        };
        let stroke = Event { stroke, ..of(KEY) };
        (stroke, format!("{name}{characters}"))
    }

    fn press(stack: u64, name: &str, characters: &str, repeated: bool) -> Step {
        let (stroke, text) = key(name, characters, repeated);
        send(stack, stroke, &[], &text)
    }

    #[test]
    fn rows_that_arrive_for_a_row_that_went_open_nothing() {
        let stack = open(&[row("Move", "", ENABLED | SUBMENU, 1)], "MoveMove");
        let load = send(stack, Event { row: 0, child: Child { can_load: true, empty: true, keyboard: false }, ..of(CHILD) }, &[], "").load;
        assert!(load != 0);
        send(stack, of(ROWS), &[row("Mute", "", ENABLED, 2)], "MuteMute");
        let late = send(stack, Event { row: 0, arrival: Arrival { request: load, under: -1, nonempty: true, ..Arrival::default() }, ..of(LOADED) }, &[], "");
        assert!(!late.opens && late.action == 0);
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
        let stack = open(&[row("Send", "↩", ENABLED, 1)], "SendSend↩");
        assert_eq!(press(stack, "return", "", true).action, 6);
        assert_eq!(press(stack, "return", "", false).action, 8);
        assert!(crate::free(stack));
    }

    #[test]
    fn a_pointer_over_a_menu_never_waits_for_a_thread_that_keeps_and_frees() {
        let page = crate::page::motion_tests::test_page(
            r#"ZStack { Rect().frame(width: 80, height: 80).id("menu.0") }"#,
        );
        let opening = Event { opening: Opening { parent: -1, ..Opening::default() }, ..Event::default() };
        let row = RowText { id: 1, source: 0, title: 0, searchable: 0, equivalent: 0, flags: 4 };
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
