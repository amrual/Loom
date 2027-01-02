use super::*;
use crate::controls::menu::AsciiMenuText;

fn row(title: &str, flags: u8) -> Row {
    Row {
        title: title.into(),
        searchable: title.into(),
        flags,
        ..Default::default()
    }
}

fn open(levels: &[(Vec<Row>, Option<usize>)]) -> MenuStack {
    let mut stack = MenuStack::new(true);
    for (i, (rows, parent)) in levels.iter().enumerate() {
        stack.rows(i, rows.clone(), *parent, None, false, 0.);
    }
    stack
}

fn two() -> MenuStack {
    open(&[
        (
            vec![row("Move", ENABLED | SUBMENU), row("Copy", ENABLED)],
            None,
        ),
        (vec![row("Work", ENABLED)], Some(0)),
    ])
}

#[test]
fn a_hover_timer_is_set_for_a_hovering_row_and_cancelled_for_another() {
    let mut stack = open(&[(
        vec![row("Disabled", 0), row("Hover", ENABLED | HOVERS)],
        None,
    )]);
    assert_eq!(stack.arm(0, Some(1), true, 0.), Some(Arm::Schedule(1)));
    assert_eq!(stack.arm(0, Some(1), true, 0.), None);
    assert_eq!(stack.arm(0, Some(0), true, 0.), Some(Arm::Cancel));
}

#[test]
fn a_row_is_lit_once_and_revealed_only_when_there_is_one() {
    let mut stack = two();
    assert_eq!(stack.select(0, Some(1), true).selected, Some(Some(1)));
    assert_eq!(stack.select(0, Some(1), true), Change::default());
    let none = stack.select(0, None, true);
    assert_eq!((none.selected, none.reveal), (Some(None), false));
    assert!(stack.select(0, Some(1), true).reveal);
}

#[test]
fn an_open_submenu_stays_another_row_replaces_it_once() {
    let mut stack = two();
    stack.select(0, Some(0), true);
    let same = stack.child(0, 0, false, false, false);
    assert!(!same.wanted && !same.open && same.change.dismiss.is_none());
    let other = stack.child(0, 1, false, false, false);
    assert!(other.wanted && other.open);
    assert_eq!(other.change.dismiss, Some(1));
    assert!(other.change.parent_cleared);
    assert_eq!((stack.count(), stack.selected(0)), (1, None));
    assert!(!stack.child(0, 2, false, false, false).wanted);
    assert!(!stack.child(1, 0, false, false, false).wanted);
}

#[test]
fn a_delayed_hover_cannot_open_a_now_disabled_submenu() {
    let mut stack = open(&[(vec![row("Move", ENABLED | SUBMENU)], None)]);
    let event = Pointer {
        rows: Rows { hovered: Some(0), highlighted: Some(0) },
        ..Default::default()
    };
    assert_eq!(stack.pointer(0, event, 0.0).open_after, Some(0));
    stack.rows(0, vec![row("Move", SUBMENU)], None, None, true, 0.0);
    assert!(!stack.child(0, 0, false, false, false).open);
    assert_eq!(stack.child(0, 0, true, true, false).load, None);
}

#[test]
fn a_submenu_is_asked_for_once_per_row() {
    let mut stack = open(&[(
        vec![
            row("Move", ENABLED | SUBMENU),
            row("Mute", ENABLED | SUBMENU),
        ],
        None,
    )]);
    let first = stack.child(0, 0, true, true, false);
    assert!(first.wanted && !first.open);
    assert!(first.load.is_some());
    assert_eq!(stack.child(0, 0, true, true, false).load, None);
    let other = stack.child(0, 1, true, true, false).load;
    assert!(other.is_some() && other != first.load);
    assert_eq!(stack.child(0, 1, true, false, false).load, None);
    let inline = stack.child(0, 1, false, true, false);
    assert!(inline.open && inline.load.is_none());
}

#[test]
fn a_replacement_in_the_same_row_can_load_its_own_submenu() {
    let mut stack = open(&[(vec![row("Folders", ENABLED | SUBMENU)], None)]);
    let first = stack.child(0, 0, true, true, false).load.unwrap();
    stack.rows(0, vec![row("Teams", ENABLED | SUBMENU)], None, None, false, 0.);
    let next = stack.child(0, 0, true, true, false).load;
    assert!(next.is_some() && next != Some(first));
    let reply = |request| Loaded {
        request,
        nonempty: true,
        same_source: true,
        under: Some(0),
        ..Default::default()
    };
    assert_eq!(stack.loaded(0, 0, reply(first)), None);
    assert_eq!(stack.loaded(0, 0, reply(next.unwrap())), Some(Some(Focus::Pointer)));
}

#[test]
fn loaded_rows_open_the_submenu_only_for_the_last_request() {
    let mut stack = open(&[(vec![row("Move", ENABLED | SUBMENU)], None)]);
    stack.select(0, Some(0), true);
    let request = stack.child(0, 0, true, true, false).load.unwrap();
    let came = Loaded {
        request,
        nonempty: true,
        same_source: true,
        under: Some(0),
        ..Default::default()
    };
    let stale = Loaded {
        request: request - 1,
        ..came
    };
    assert_eq!(stack.loaded(0, 0, stale), None);
    assert_eq!(stack.loaded(0, 0, came), Some(Some(Focus::Pointer)));
    assert_eq!(stack.loaded(0, 0, came), None);
}

#[test]
fn rows_that_come_after_the_pointer_left_are_kept_and_open_nothing() {
    let mut stack = open(&[(vec![row("Move", ENABLED | SUBMENU)], None)]);
    let request = stack.child(0, 0, true, true, false).load.unwrap();
    let came = Loaded {
        request,
        nonempty: true,
        same_source: true,
        ..Default::default()
    };
    assert_eq!(stack.loaded(0, 0, came), Some(None));
}

#[test]
fn a_left_submenu_closes_unless_keys_were_pressed_or_the_pointer_came_back() {
    let mut stack = two();
    let revision = stack.keyboard_revision();
    assert_eq!(stack.cancel_due(1, revision + 1, false, Some(1)), Change::default());
    assert_eq!(stack.cancel_due(1, revision, false, Some(0)), Change::default());
    assert_eq!(stack.cancel_due(1, revision, true, None), Change::default());
    assert_eq!(stack.cancel_due(0, revision, false, Some(1)), Change::default());
    assert_eq!(stack.cancel_due(1, revision, false, Some(1)).dismiss, Some(1));
    assert_eq!(stack.count(), 1);
}

fn press(stack: &mut MenuStack, name: &str, characters: &str, now: f64) -> KeyChange {
    let key = MenuKey {
        name,
        characters,
        ..Default::default()
    };
    stack.key(&AsciiMenuText, key, false, now)
}

#[test]
fn escape_closes_one_level_at_a_time() {
    let mut stack = two();
    stack.select(0, Some(0), true);
    let back = press(&mut stack, "escape", "", 1.);
    assert_eq!(back.action, KeyAction::Back);
    assert!(back.quiet);
    assert_eq!(back.change.dismiss, Some(1));
    assert_eq!((stack.count(), stack.selected(0)), (1, Some(0)));
    assert_eq!(press(&mut stack, "escape", "", 2.).action, KeyAction::Close);
}

#[test]
fn letters_add_up_until_the_search_rests() {
    let mut stack = open(&[(
        vec![
            row("Copy", ENABLED),
            row("Clear", ENABLED),
            row("Leave", ENABLED),
        ],
        None,
    )]);
    press(&mut stack, "", "c", 10.);
    press(&mut stack, "", "l", 10.2);
    assert_eq!(stack.selected(0), Some(1));
    press(&mut stack, "", "l", 10.6);
    assert_eq!(stack.selected(0), Some(2));
}

#[test]
fn a_submenu_asked_for_with_the_keyboard_starts_at_its_first_row() {
    let mut stack = open(&[
        (vec![row("Move", ENABLED | SUBMENU)], None),
        (
            vec![row("", SEPARATOR | ENABLED), row("Work", ENABLED)],
            Some(0),
        ),
    ]);
    assert_eq!(stack.child(0, 0, false, false, false).change, Change::default());
    assert_eq!(stack.child(0, 0, false, false, true).change.selected, Some(Some(1)));
}

#[test]
fn changing_playback_speed_keeps_return_on_the_chosen_quality() {
    let options = |reset| {
        let mut rows = vec![row("Speed", ENABLED | INERT), row("", SEPARATOR)];
        if reset {
            rows.extend([row("Reset", ENABLED), row("", SEPARATOR)]);
        }
        rows.extend([row("Auto", ENABLED), row("720p", ENABLED), row("480p", ENABLED)]);
        rows
    };
    for (reset, before, after) in [(true, 4, 2), (false, 2, 4)] {
        let mut stack = open(&[(options(reset), None)]);
        press(&mut stack, "", "a", 0.);
        assert_eq!(stack.selected(0), Some(before));
        stack.pointer(0, Pointer::default(), 0.1);
        let change = stack.rows(0, options(!reset), None, None, false, 0.2);
        let key = MenuKey { name: "return", return_flags: Some(0), ..Default::default() };
        let picked = stack.key(&AsciiMenuText, key, false, 0.3);
        assert_eq!(picked.action, KeyAction::Activate(after));
        assert_eq!(change.change.selected, Some(Some(after)));
    }
}

#[test]
fn a_missing_disabled_or_ambiguous_quality_leaves_no_selection() {
    for (before, after) in [
        (vec![row("Auto", ENABLED)], vec![]),
        (vec![row("Auto", ENABLED)], vec![row("Reset", ENABLED), row("Auto", 0)]),
        (vec![row("Auto", ENABLED)], vec![row("Reset", ENABLED), row("Auto", ENABLED), row("Auto", ENABLED)]),
        (vec![row("Auto", ENABLED), row("Auto", ENABLED)], vec![row("Auto", ENABLED)]),
    ] {
        let mut stack = open(&[(before, None)]);
        press(&mut stack, "down", "", 0.);
        assert_eq!(stack.selected(0), Some(0));
        stack.rows(0, after, None, None, false, 0.1);
        assert_eq!(stack.selected(0), None);
    }
}

#[test]
fn new_rows_move_the_selection_with_its_row_and_close_a_lost_submenu() {
    let branch = |title: &str, id| Row {
        id,
        ..row(title, ENABLED | SUBMENU)
    };
    let mut stack = open(&[
        (vec![branch("a", 1), branch("b", 2)], None),
        (vec![row("Leaf", ENABLED)], Some(1)),
    ]);
    stack.select(0, Some(1), true);
    let moved = stack.rows(
        0,
        vec![branch("c", 3), branch("a", 1), branch("b", 2)],
        None,
        None,
        false,
        0.,
    );
    assert_eq!(moved.child_parent, Some(2));
    assert_eq!(moved.change.selected, Some(Some(2)));
    assert_eq!(moved.change.dismiss, None);
    let gone = stack.rows(0, vec![branch("a", 1)], None, None, false, 0.);
    assert_eq!(gone.change.dismiss, Some(1));
    assert_eq!((stack.count(), stack.selected(0)), (1, None));
}

#[test]
fn a_pointer_on_its_way_keeps_the_parent_row_lit() {
    let mut stack = open(&[(vec![row("Move", ENABLED | SUBMENU), row("Copy", ENABLED)], None)]);
    stack.rows(1, vec![row("Work", ENABLED)], Some(0), Some(Point { x: 0., y: 10. }), false, 0.);
    let event = Pointer {
        rows: Rows {
            hovered: Some(1),
            highlighted: Some(1),
        },
        at: Point { x: 40., y: 14. },
        submenu: Frame {
            x: 80.,
            y: 0.,
            width: 80.,
            height: 100.,
        },
        ..Default::default()
    };
    stack.select(0, Some(1), true);
    let held = stack.pointer(0, event, 0.);
    assert!(held.rest && held.stop_submenu && !held.cancel_child);
    assert_eq!(stack.selected(0), Some(0));
    assert_eq!(stack.hovered(0), Some(0));
    let rested = stack.pointer(
        0,
        Pointer {
            rested: true,
            ..event
        }, 0.);
    assert!(rested.cancel_child && rested.stop_submenu);
    assert_eq!(stack.hovered(0), Some(1));
}

fn under(row: Option<usize>, inside: bool) -> impl Fn(usize, &[u8]) -> Spot {
    move |_, _| Spot { row, inside }
}

fn over(row: usize, x: f64, y: f64) -> Pointer {
    Pointer {
        rows: Rows {
            hovered: Some(row),
            highlighted: Some(row),
        },
        at: Point { x, y },
        submenu: Frame {
            x: 80.,
            y: 0.,
            width: 80.,
            height: 100.,
        },
        handles_hover: true,
        ..Default::default()
    }
}

fn parent() -> MenuStack {
    open(&[(
        vec![
            row("Move", ENABLED | SUBMENU),
            row("Copy", ENABLED | HOVERS),
        ],
        None,
    )])
}

#[test]
fn a_submenu_row_opens_when_its_time_is_up_and_the_pointer_is_still_there() {
    let mut stack = parent();
    stack.pointer(0, over(0, 10., 10.), 1.);
    assert!((stack.wake(1.).unwrap() - submenu::OPEN_DELAY).abs() < 1e-9);
    assert_eq!(stack.due(1.1, under(Some(0), false)), Due::Nothing);
    assert_eq!(stack.due(1.157, under(Some(0), false)), Due::Open { level: 0, row: 0 });
    assert_eq!(stack.wake(1.2), None);
    stack.pointer(0, over(0, 11., 10.), 2.);
    assert_eq!(stack.due(3., under(Some(1), false)), Due::Nothing);
    assert_eq!(stack.wake(3.), None);
}

#[test]
fn a_submenu_opened_by_hover_starts_its_own_search() {
    let mut stack = parent();
    press(&mut stack, "", "m", 1.);
    stack.pointer(0, over(0, 10., 10.), 1.01);
    assert_eq!(stack.due(1.17, under(Some(0), false)), Due::Open { level: 0, row: 0 });
    stack.rows(1, vec![row("Home", ENABLED), row("Work", ENABLED)], Some(0), None, false, 1.17);
    press(&mut stack, "", "w", 1.2);
    assert_eq!(stack.selected(1), Some(1));
}

#[test]
fn a_submenu_closed_by_hover_leaves_its_search_behind() {
    let mut stack = parent();
    stack.rows(1, vec![row("Work", ENABLED)], Some(0), None, false, 1.);
    press(&mut stack, "", "w", 1.1);
    stack.pointer(0, over(1, 10., 40.), 1.11);
    assert!(matches!(stack.due(1.22, under(None, false)), Due::Cancel(_)));
    assert_eq!(stack.count(), 1);
    press(&mut stack, "", "m", 1.25);
    assert_eq!(stack.selected(0), Some(0));
}

#[test]
fn a_submenu_row_under_the_pointer_is_lit_where_it_is() {
    for (pointed, reveals) in [(Some(0), false), (Some(1), true), (None, true)] {
        let mut stack = two();
        stack.dismiss(1, &mut Change::default());
        if let Some(row) = pointed {
            stack.pointer(0, over(row, 0., 0.), 0.);
        }
        let lit = stack.light(0, Some(0), true);
        assert_eq!((lit.selected, lit.reveal), (Some(Some(0)), reveals), "{pointed:?}");
    }
    let mut stack = two();
    stack.pointer(0, over(0, 0., 0.), 0.);
    assert!(press(&mut stack, "down", "", 0.).change.reveal);
}

#[test]
fn a_hovering_row_is_told_after_half_a_second_and_leaving_forgets_it() {
    let mut stack = parent();
    stack.pointer(0, over(1, 10., 40.), 1.);
    assert_eq!(stack.due(1.499, under(Some(1), false)), Due::Nothing);
    assert_eq!(stack.due(1.5, under(Some(1), false)), Due::Hover { level: 0, row: 1 });
    stack.exited(0, true, 2.);
    stack.pointer(0, over(1, 10., 40.), 3.);
    stack.exited(0, true, 3.1);
    assert_eq!(stack.wake(3.1), None);
}

#[test]
fn a_left_submenu_is_closed_after_a_tenth_unless_a_key_came_first() {
    for keyed in [false, true] {
        let mut stack = two();
        stack.pointer(0, over(1, 10., 40.), 1.);
        assert!((stack.wake(1.).unwrap() - submenu::CLOSE_DELAY).abs() < 1e-9);
        if keyed {
            press(&mut stack, "shift", "", 1.05);
        }
        let due = stack.due(1.1, under(None, false));
        match due {
            Due::Cancel(change) => assert_eq!(change.dismiss, (!keyed).then_some(1)),
            other => panic!("{other:?}"),
        }
        assert_eq!(stack.count(), if keyed { 2 } else { 1 });
    }
}

#[test]
fn a_pointer_on_its_way_to_a_submenu_is_asked_again_after_it_rests() {
    let mut stack = two();
    stack.pointer(1, over(0, 90., 10.), 0.);
    stack.pointer(0, over(0, 20., 10.), 0.5);
    stack.pointer(0, over(1, 40., 14.), 1.);
    assert!((stack.wake(1.).unwrap() - submenu::WAY_REST).abs() < 1e-9);
    assert_eq!(stack.due(1.3, under(None, false)), Due::Rest { level: 0 });
}

#[test]
fn a_hover_menu_closes_a_tenth_after_the_pointer_left_and_not_if_it_came_back() {
    let mut stack = parent();
    stack.check_hover(false, 1.);
    stack.check_hover(false, 1.05);
    assert_eq!(stack.due(1.1, under(None, false)), Due::Close);
    stack.check_hover(false, 2.);
    stack.check_hover(true, 2.05);
    assert_eq!(stack.wake(2.05), None);
    stack.check_hover(false, 3.);
    stack.pointer(0, over(0, 1., 1.), 3.05);
    assert_eq!(stack.due(3.1, under(None, false)), Due::Nothing);
}

#[test]
fn a_shortcut_waits_a_fiftieth_and_is_dropped_when_the_rows_change() {
    let mut stack = parent();
    assert!(stack.shortcut(0, 1, 1.));
    assert!(!stack.shortcut(0, 0, 1.01));
    assert_eq!(stack.due(1.02, under(None, false)), Due::Shortcut { level: 0, row: 1 });
    assert!(stack.shortcut(0, 1, 2.));
    stack.rows(0, vec![row("Other", ENABLED)], None, None, false, 2.01);
    assert_eq!(stack.due(2.02, under(None, false)), Due::Nothing);
}

#[test]
fn two_deadlines_at_once_are_taken_one_by_one() {
    let mut stack = parent();
    stack.pointer(0, over(1, 10., 40.), 1.);
    stack.check_hover(false, 1.4);
    assert_eq!(stack.due(1.5, under(None, false)), Due::Hover { level: 0, row: 1 });
    assert_eq!(stack.wake(1.5), Some(0.));
    assert_eq!(stack.due(1.5, under(None, false)), Due::Close);
    assert_eq!(stack.wake(1.5), None);
}

#[test]
fn a_keyboard_submenu_lights_its_first_row() {
    let mut stack = parent();
    let opened = stack.rows(1, vec![row("Work", ENABLED)], Some(0), None, true, 0.);
    assert_eq!(opened.change.selected, Some(Some(0)));
    let again = stack.child(0, 0, false, false, true);
    assert!(!again.wanted && again.change.selected.is_none());
}

#[test]
fn the_delays_of_a_menu() {
    assert_eq!(submenu::OPEN_DELAY, 0.157);
    assert_eq!(submenu::CLOSE_DELAY, 0.1);
    assert_eq!(submenu::HOVER_DELAY, 0.5);
    assert_eq!(submenu::WAY_REST, 0.3);
    assert_eq!(submenu::SHORTCUT_DELAY, 0.02);
}

#[test]
fn new_rows_drop_the_hover_that_waited() {
    let mut stack = parent();
    stack.pointer(0, over(1, 10., 40.), 1.);
    stack.rows(0, vec![row("Other", ENABLED | HOVERS)], None, None, false, 1.1);
    assert_eq!(stack.due(9., under(None, false)), Due::Nothing);
    assert_eq!(stack.arm(0, Some(0), true, 9.), Some(Arm::Schedule(0)));
}

#[test]
fn a_path_follows_the_parents() {
    let leaf = || vec![row("Leaf", ENABLED)];
    let stack = open(&[(leaf(), None), (leaf(), Some(2)), (leaf(), Some(1))]);
    assert_eq!(stack.path(2, 0).collect::<Vec<_>>(), [2, 1, 0]);
}

#[test]
fn a_hover_starts_again_on_another_row_and_is_told_once_with_its_path() {
    let rows = vec![
        row("Default", ENABLED | HOVERS),
        row("None", ENABLED | HOVERS),
        row("Off", HOVERS),
        row("Plain", ENABLED),
    ];
    let mut stack = open(&[(vec![row("Sound", ENABLED | SUBMENU)], None), (rows, Some(1))]);
    assert_eq!(stack.arm(1, Some(0), true, 1.), Some(Arm::Schedule(0)));
    assert_eq!(stack.arm(1, Some(1), true, 1.2), Some(Arm::Schedule(1)));
    assert_eq!(stack.due(1.5, under(None, false)), Due::Nothing);
    assert_eq!(stack.due(1.7, under(None, false)), Due::Hover { level: 1, row: 1 });
    assert_eq!(stack.path(1, 1).collect::<Vec<_>>(), [1, 1]);
    assert_eq!(stack.arm(1, Some(1), true, 2.), None);
    assert_eq!(stack.wake(2.), None);
    for row in [2, 3] {
        stack.arm(1, Some(row), true, 2.);
        assert_eq!(stack.wake(2.), None, "{row}");
    }
    stack.arm(1, Some(0), true, 3.);
    assert_eq!(stack.arm(1, None, true, 3.1), Some(Arm::Cancel));
    assert_eq!(stack.wake(3.1), None);
    stack.arm(1, Some(0), false, 4.);
    assert_eq!(stack.wake(4.), None);
}


fn named(id: u64, title: &str, flags: u8) -> Row {
    Row { id, source: id, ..row(title, flags) }
}

#[test]
fn a_submenu_that_loads_is_asked_for_again_when_its_selected_row_moves() {
    let folders = || named(1, "Folders", ENABLED | SUBMENU);
    let pin = || named(2, "Pin", ENABLED);
    for (selects, title, present) in [(true, "Folders", Some(1)), (false, "Folders", None), (true, "", None)] {
        let mut stack = open(&[(vec![folders()], None)]);
        stack.select(0, selects.then_some(0), true);
        let first = stack.child(0, 0, true, true, true).load.unwrap();
        let moved = if title.is_empty() { named(1, "Folders", ENABLED) } else { folders() };
        let change = stack.rows(0, vec![pin(), moved], None, None, false, 0.);
        assert_eq!(change.present, present);
        if present.is_some() {
            let request = stack.child(0, 1, true, true, false).load.unwrap();
            let came = Loaded { request, nonempty: true, same_source: true, has_source: true, under: None };
            assert_eq!(stack.loaded(0, 0, Loaded { request: first, ..came }), None);
            assert_eq!(stack.loaded(0, 1, came), Some(Some(Focus::Keyboard)));
        }
    }
}

fn on(row: usize) -> Pointer {
    Pointer { rows: Rows { hovered: Some(row), highlighted: Some(row) }, ..Default::default() }
}

#[test]
fn another_submenu_row_under_a_resting_pointer_opens_unless_a_submenu_is_open() {
    let folders = || named(1, "Folders", ENABLED | SUBMENU);
    let teams = || named(2, "Teams", ENABLED | SUBMENU);
    let waits = |opened: bool, rows: Vec<Row>| {
        let mut stack = open(&[(vec![folders()], None)]);
        stack.pointer(0, on(0), 0.);
        stack.due(0.2, |_, _| Spot::default());
        if opened {
            stack.rows(1, vec![row("Work", ENABLED)], Some(0), None, false, 0.2);
        }
        assert_eq!(stack.wake(1.), None);
        stack.rows(0, rows, None, None, false, 1.);
        stack.wake(1.).is_some()
    };
    assert!(waits(true, vec![teams()]));
    assert!(waits(false, vec![teams(), folders()]));
    assert!(!waits(true, vec![teams(), folders()]));
    assert!(!waits(false, vec![named(1, "All folders", ENABLED | SUBMENU)]));
}

#[test]
fn a_row_under_the_pointer_goes_dark_when_it_is_disabled() {
    for (flags, hovered) in [(ENABLED, Some(0)), (0, None), (SEPARATOR, None)] {
        let mut stack = open(&[(vec![named(1, "Copy", ENABLED), named(2, "Pin", ENABLED)], None)]);
        stack.pointer(0, on(0), 0.);
        assert_eq!(stack.hovered(0), Some(0));
        let change = stack.rows(0, vec![named(1, "Copy", flags), named(2, "Pin", ENABLED)], None, None, false, 1.);
        assert_eq!((stack.hovered(0), change.clear_hover), (hovered, hovered.is_none()));
    }
}

#[test]
fn a_page_of_rows_added_below_keeps_the_selected_row() {
    for names in [["", ""], ["Alex", "Alex"]] {
        let mut stack = open(&[(names.map(|name| row(name, ENABLED)).to_vec(), None)]);
        press(&mut stack, "down", "", 0.);
        press(&mut stack, "down", "", 0.1);
        assert_eq!(stack.selected(0), Some(1));
        stack.rows(0, [names[0], names[1], "Maria"].map(|name| row(name, ENABLED)).to_vec(), None, None, false, 0.2);
        assert_eq!(stack.selected(0), Some(1));
    }
}

#[test]
fn a_page_of_people_above_the_emoji_pack_row_keeps_the_selected_person() {
    let list = |people: &[&str]| {
        let mut rows: Vec<_> = people.iter().map(|&p| row(p, ENABLED)).collect();
        rows.extend([row("", SEPARATOR), row("Pack", ENABLED)]);
        rows
    };
    let mut stack = open(&[(list(&["Alex", "Alex"]), None)]);
    press(&mut stack, "down", "", 0.);
    press(&mut stack, "down", "", 0.);
    assert_eq!(stack.selected(0), Some(1));
    stack.rows(0, list(&["Alex", "Alex", "Maria"]), None, None, false, 0.1);
    assert_eq!(stack.selected(0), Some(1));
}

fn enter(stack: &mut MenuStack, repeat: bool, now: f64) -> KeyAction {
    let key = MenuKey {
        name: "return",
        repeat,
        return_flags: Some(0),
        ..Default::default()
    };
    stack.key(&AsciiMenuText, key, false, now).action
}

fn open_by_held_return(titles: &[&str]) -> MenuStack {
    let mut stack = open(&[(vec![row("Sponsor Info", ENABLED | SUBMENU)], None)]);
    press(&mut stack, "down", "", 0.1);
    assert_eq!(enter(&mut stack, false, 0.2), KeyAction::Activate(0));
    assert_eq!(stack.activate(0, 0, false), crate::controls::submenu::Activation::Submenu(crate::controls::submenu::Focus::Keyboard));
    assert!(stack.child(0, 0, false, false, true).open);
    let rows = titles.iter().map(|&title| row(title, ENABLED)).collect();
    stack.rows(1, rows, Some(0), None, true, 0.2);
    stack
}

#[test]
fn return_held_past_the_opening_of_a_submenu_picks_nothing() {
    let mut stack = open_by_held_return(&["Sponsor", "Website"]);
    assert_eq!(stack.selected(1), Some(0));
    for now in [0.7, 0.73, 0.76] {
        assert_eq!(enter(&mut stack, true, now), KeyAction::Consume);
    }
    assert_eq!(stack.selected(1), Some(0));
    assert_eq!(enter(&mut stack, false, 1.), KeyAction::Activate(0));
}

#[test]
fn held_return_does_not_pick_the_last_row_either_and_arrows_still_repeat() {
    let mut stack = open_by_held_return(&["Sponsor", "Website"]);
    let down = MenuKey {
        name: "down",
        repeat: true,
        ..Default::default()
    };
    stack.key(&AsciiMenuText, down, false, 0.7);
    assert_eq!(stack.selected(1), Some(1));
    assert_eq!(enter(&mut stack, true, 0.8), KeyAction::Consume);
    assert_eq!(enter(&mut stack, false, 1.), KeyAction::Activate(1));
}

fn sounds() -> MenuStack {
    open(&[(
        vec![row("Default", ENABLED | HOVERS), row("None", ENABLED | HOVERS)],
        None,
    )])
}

#[test]
fn a_row_scrolled_from_under_a_still_pointer_is_not_previewed() {
    let mut stack = sounds();
    stack.pointer(0, over(0, 10., 10.), 1.);
    assert_eq!(stack.due(1.5, under(Some(1), true)), Due::Nothing);
    assert_eq!(stack.wake(1.5), None);
    for at in [2., 3.] {
        stack.pointer(0, over(0, 10., 10.), at);
        assert_eq!(stack.due(at + 0.5, under(Some(0), true)), Due::Hover { level: 0, row: 0 });
        stack.exited(0, true, at + 0.6);
    }
    stack.pointer(0, over(0, 10., 10.), 4.);
    assert_eq!(stack.due(4.5, under(None, true)), Due::Nothing);
}

#[test]
fn a_preview_is_not_left_over_after_a_key_or_a_closed_menu() {
    let mut stack = sounds();
    stack.pointer(0, over(0, 10., 10.), 1.);
    press(&mut stack, "down", "", 1.2);
    assert_eq!(stack.wake(1.2), None);
    stack.pointer(0, over(1, 10., 40.), 2.);
    stack.check_hover(false, 2.1);
    assert_eq!(stack.due(2.2, under(None, false)), Due::Close);
}

fn cross(stack: &mut MenuStack, at: f64) {
    stack.pointer(0, over(1, 10., 40.), at);
    stack.exited(0, true, at + 0.03);
}

#[test]
fn a_submenu_left_again_gets_the_whole_tenth() {
    let mut stack = two();
    for start in [1., 1.09] {
        cross(&mut stack, start);
        stack.pointer(1, over(0, 90., 10.), start + 0.03);
        stack.exited(1, true, start + 0.06);
    }
    stack.pointer(0, over(1, 10., 40.), 1.18);
    assert_eq!(stack.due(1.201, under(Some(1), false)), Due::Nothing);
    assert_eq!(stack.count(), 2);
    assert!((stack.wake(1.201).unwrap() - 0.079).abs() < 1e-9);
    stack.due(1.281, under(Some(1), false));
    assert_eq!(stack.count(), 1);
}

#[test]
fn a_return_to_the_parent_row_restarts_the_tenth() {
    let mut stack = two();
    stack.select(0, Some(0), true);
    stack.pointer(0, over(1, 10., 40.), 1.);
    stack.pointer(0, over(0, 10., 10.), 1.03);
    stack.pointer(0, over(1, 10., 40.), 1.09);
    while stack.wake(1.15) == Some(0.) {
        stack.due(1.15, under(Some(1), false));
    }
    assert_eq!(stack.count(), 2);
}

#[test]
fn a_submenu_left_once_still_closes_after_a_tenth() {
    let mut stack = two();
    stack.pointer(0, over(1, 10., 40.), 1.);
    stack.pointer(0, over(1, 12., 40.), 1.05);
    assert!((stack.wake(1.05).unwrap() - 0.05).abs() < 1e-9);
    let Due::Cancel(change) = stack.due(1.101, under(Some(1), false)) else {
        panic!("no cancel");
    };
    assert_eq!(change.dismiss, Some(1));
}
