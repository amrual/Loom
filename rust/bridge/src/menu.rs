use crate::scroll::ControlRect;
use loom_runtime::controls::{
    Point,
    menu::MenuEntry,
    menu_events::{self, MenuContext, MenuEvent, MenuRoute},
    submenu::{self, Activation, Arm, Entry, Focus, Rows},
};
use loom_runtime::model::Frame;

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Context {
    hover: bool,
    consume_outside: bool,
    blocks_parent: bool,
    window_keyboard: bool,
    in_menu: bool,
    side_panel: bool,
    parent_event: bool,
    routed: bool,
    expanded: bool,
    in_expanded: bool,
    top: bool,
    moved: f64,
    held: f64,
    pub(crate) hover_known: bool,
    pub(crate) hover_inside: bool,
}

#[cfg(test)]
impl Context {
    /// A pointer over the menu, this far from its opening press and this long after it.
    pub fn inside(moved: f64, held: f64) -> Self {
        Self { in_menu: true, routed: true, moved, held, ..Self::default() }
    }

    /// A key of the window under a menu, which the menu takes.
    pub fn parent(blocks_parent: bool) -> Self {
        Self { parent_event: true, blocks_parent, ..Self::default() }
    }
}

#[repr(C)]
pub struct Route {
    pub wake: f64,
    pub action: u32,
    pub swallow: bool,
    pub interacted: bool,
    pub consume_token: bool,
}

/// The answer after a caught panic: nothing to do, and the deadline that runs stays.
impl Default for Route {
    fn default() -> Self {
        Self {
            wake: -2.,
            action: 0,
            swallow: false,
            interacted: false,
            consume_token: false,
        }
    }
}

pub const KEY: u32 = 2;
pub const CHECK_HOVER: u32 = 7;

pub fn event(code: u32) -> MenuEvent {
    use MenuEvent::*;
    match code {
        0 => LeftDown,
        1 => RightDown,
        2 => OtherDown,
        3 => LeftUp,
        4 => RightUp,
        5 => Moved,
        6 => Entered,
        7 => Exited,
        8 => Wheel,
        65536..=131071 => Key(code as u16),
        _ => Other,
    }
}

pub fn route(code: u32, c: Context, mut interacted: bool) -> Route {
    let mut consume_token = false;
    let decision = menu_events::route(
        event(code),
        MenuContext {
            hover: c.hover,
            consume_outside: c.consume_outside,
            blocks_parent: c.blocks_parent,
            window_keyboard: c.window_keyboard,
            in_menu: c.in_menu,
            side_panel: c.side_panel,
            parent_event: c.parent_event,
            routed: c.routed,
            expanded: c.expanded,
            in_expanded: c.in_expanded,
            top: c.top,
            moved: c.moved,
            held: c.held,
        },
        &mut interacted,
        || {
            consume_token = true;
            false
        },
    );
    let (action, swallow) = match decision {
        MenuRoute::Pass => (0, false),
        MenuRoute::Swallow => (1, true),
        MenuRoute::Key {
            swallow_if_unhandled,
        } => (2, swallow_if_unhandled),
        MenuRoute::OutsideDrag => (3, true),
        MenuRoute::Close { swallow } => (4, swallow),
        MenuRoute::CloseAsync => (5, false),
        MenuRoute::CloseUnanimated { swallow } => (6, swallow),
        MenuRoute::CheckHover { swallow } => (7, swallow),
        MenuRoute::Pick => (8, true),
    };
    Route {
        wake: -2.,
        action,
        swallow,
        interacted,
        consume_token,
    }
}

pub(crate) fn entry(bits: u8) -> Entry {
    Entry {
        selectable: bits & 3 == 0,
        enabled: bits & 4 != 0,
        submenu: bits & 8 != 0,
        picks_with_submenu: bits & 16 != 0,
        hovers: bits & 32 != 0,
        ..Default::default()
    }
}

fn index(row: isize) -> Option<usize> {
    row.try_into().ok()
}
fn output(row: Option<usize>) -> isize {
    row.map_or(-1, |i| i as isize)
}
fn item(bits: u8) -> MenuEntry<'static> {
    MenuEntry {
        searchable: "",
        equivalent: "",
        enabled: bits & 4 != 0,
        separator: bits & 1 != 0,
        inert: bits & 2 != 0,
        submenu: bits & 8 != 0,
    }
}

pub fn place(
    mut request: loom_motion::menu::Place,
    min: f64,
    max: f64,
    screen_width: f64,
    screen_height: f64,
    overlay: bool,
    limits: &[f64],
) -> loom_motion::menu::Placed {
    if min.is_nan() {
        return request.placed();
    }
    let margin = if overlay { submenu::SCREEN_MARGIN - 2. * loom_motion::menu::INSET } else { 0. };
    let (size, scrolls) = submenu::size(
        Point { x: request.content.width, y: request.content.height },
        min,
        max,
        Point { x: screen_width + margin, y: screen_height + margin },
        limits.iter().copied(),
    );
    request.content = MenuSize { width: size.x, height: size.y };
    loom_motion::menu::Placed { scrolls, ..request.placed() }
}

#[cfg(test)]
#[test]
fn outside_press_is_consumed_before_following_the_drag() {
    for code in 0..=2 {
        let context = Context { consume_outside: true, ..Context::default() };
        let pressed = route(code, context, false);
        assert_eq!((pressed.action, pressed.swallow), (3, true));
        let inside = route(code, Context::inside(0., 0.), false);
        assert_eq!((inside.action, inside.swallow), (0, false));
    }
}

#[cfg(test)]
#[test]
fn menu_place_clamps_width_and_height_limits_for_scrolling() {
    let empty = MenuRect::new(0., 0., f64::NAN, 0.);
    let request = |width, height| loom_motion::menu::Place {
        shown: empty,
        row: empty,
        button: empty,
        source: empty,
        parent: empty,
        owner: empty,
        screen: empty,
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
        rtl: false,
        outer: false,
    };
    let sizing = place(request(50., 100.), 100., 120., 400., 300., false, &[80., 0.]);
    assert!(sizing.scrolls);
    assert_eq!((sizing.content.width, sizing.content.height), (100., 80.));
    assert_eq!((sizing.frame.size.width, sizing.frame.size.height), (140., 120.));
    let wide = request(500., 40.);
    assert_eq!(place(wide, 100., 600., 350., 900., false, &[]).content.width, 150.);
    for width in [f64::INFINITY, 0.] {
        assert_eq!(place(wide, 100., 600., width, 900., false, &[]).content.width, 500.);
    }
}

#[cfg(test)]
mod keyboard_tests {
    use super::*;
    use loom_runtime::controls::{
        keyboard::{COMMAND, CONTROL, OPTION, SHIFT},
        menu::{MenuAction, MenuKey, MenuKeyboard, UnicodeMenuText},
    };
    #[test]
    fn typed_letters_find_the_same_row_as_in_swift() {
        let found = |titles: [&'static str; 2], typed: &[&str]| {
            let rows = titles.map(|searchable| MenuEntry {
                searchable,
                ..item(4)
            });
            let mut keyboard = MenuKeyboard::new(true);
            typed.iter().fold(None, |row, letter| {
                match keyboard.type_text(&UnicodeMenuText, letter, 1., &rows, row) {
                    Ok(MenuAction::Search(Some(next))) => Some(next),
                    _ => row,
                }
            })
        };
        assert_eq!(found(["\u{200b}Copy", "Cut"], &["c"]), Some(0));
        let split = ["E\u{301}cole", "Echo"];
        assert_eq!(found(split, &["é"]), Some(0));
        assert_eq!(found(split, &["e"]), Some(1));
        assert_eq!(found(["École", "Echo"], &["e\u{301}"]), Some(0));
        let tones = ["\u{e19}\u{e01}", "\u{e19}\u{e49}\u{e33}"];
        assert_eq!(found(tones, &["\u{e19}", "\u{e49}", "\u{e33}"]), Some(1));
        assert_eq!(found(["Αποδοχή", "Αποστολή"], &["Α", "Π", "Ο", "Σ"]), Some(1));
    }

    fn row(searchable: &str, bits: u8) -> MenuEntry<'_> {
        MenuEntry { searchable, ..item(bits) }
    }
    fn key<'a>(name: &'a str, characters: &'a str) -> MenuKey<'a> {
        MenuKey { name, characters, return_flags: Some(0), ..Default::default() }
    }
    fn command<'a>(name: &'a str, characters: &'a str) -> MenuKey<'a> {
        MenuKey { flags: COMMAND, return_flags: Some(COMMAND), ..key(name, characters) }
    }
    type Place = (Option<usize>, Option<usize>, Option<usize>);
    #[track_caller]
    fn check(
        keyboard: &mut MenuKeyboard,
        rows: &[MenuEntry<'_>],
        key: MenuKey<'_>,
        at: Place,
        rtl: bool,
        action: MenuAction<'_>,
    ) {
        assert_eq!(keyboard.press(&UnicodeMenuText, key, rows, at.0, at.1, at.2, rtl).unwrap(), action);
    }

    #[test]
    fn escape_leaves_an_open_submenu_before_it_closes_the_menu() {
        for (submenus, at, action) in [
            (false, (None, None, Some(2)), MenuAction::Close),
            (true, (None, None, Some(2)), MenuAction::Back(2)),
            (true, (Some(0), None, None), MenuAction::Close),
        ] {
            check(&mut MenuKeyboard::new(submenus), &[row("Copy", 4)], key("escape", ""), at, false, action);
        }
    }

    #[test]
    fn side_arrows_follow_the_reading_direction() {
        let rows = [row("Copy", 4), row("More", 12)];
        let (mut plain, mut nested) = (MenuKeyboard::new(false), MenuKeyboard::new(true));
        for (forward, back, rtl) in [("right", "left", false), ("left", "right", true)] {
            check(&mut nested, &rows, key(forward, ""), (Some(1), None, Some(0)), rtl, MenuAction::Activate(1));
            check(&mut nested, &rows, key(back, ""), (Some(1), None, Some(0)), rtl, MenuAction::Back(0));
            check(&mut nested, &rows, key(back, ""), (Some(1), None, None), rtl, MenuAction::Pass);
        }
        check(&mut plain, &rows[1..], key("right", ""), (Some(0), None, None), false, MenuAction::Pass);
        check(&mut plain, &rows[1..], key("left", ""), (Some(0), None, Some(0)), false, MenuAction::Pass);
    }

    #[test]
    fn the_forward_arrow_opens_the_selected_row_or_else_the_hovered_one() {
        let rows = [row("Copy", 4), row("Folders", 12)];
        let mut keyboard = MenuKeyboard::new(true);
        for (selected, hovered, action) in [
            (None, Some(1), MenuAction::Activate(1)),
            (Some(0), Some(1), MenuAction::Consume),
            (Some(2), None, MenuAction::Consume),
            (None, None, MenuAction::Consume),
        ] {
            check(&mut keyboard, &rows, key("right", ""), (selected, hovered, None), false, action);
        }
    }

    #[test]
    fn vertical_arrows_wrap_from_the_hovered_row_only_with_submenu_keys() {
        let rows = [row("Copy", 4), row("Paste", 0), row("", 5), row("More", 12)];
        for (submenus, name, selected, hovered, next) in [
            (false, "down", None, Some(1), 0),
            (false, "down", Some(0), None, 1),
            (false, "down", Some(3), None, 3),
            (false, "up", None, None, 3),
            (true, "down", None, Some(0), 3),
            (true, "down", Some(3), Some(0), 0),
            (true, "up", Some(0), None, 3),
        ] {
            let action = MenuAction::Select(Some(next));
            check(&mut MenuKeyboard::new(submenus), &rows, key(name, ""), (selected, hovered, None), false, action);
        }
        let place = (Some(0), None, None);
        check(&mut MenuKeyboard::new(true), &rows[1..3], key("down", ""), place, false, MenuAction::Select(None));
    }

    #[test]
    fn typing_extends_the_search_until_it_ends() {
        let rows = [row("New Window", 4), row("New Folder", 4), row("Folder", 4)];
        let mut keyboard = MenuKeyboard::new(false);
        for (key, selected, action) in [
            (key("space", " "), None, MenuAction::Consume),
            (command("space", " "), None, MenuAction::Pass),
            (key("", "n"), None, MenuAction::Search(Some(0))),
            (key("", "E"), None, MenuAction::Search(Some(0))),
            (key("", "w"), None, MenuAction::Search(Some(0))),
            (key("space", " "), Some(0), MenuAction::Search(Some(0))),
            (key("", "f"), Some(0), MenuAction::Search(Some(1))),
            (key("", "x"), Some(1), MenuAction::Search(None)),
            (key("", "f"), Some(1), MenuAction::Search(None)),
        ] {
            check(&mut keyboard, &rows, key, (selected, None, None), false, action);
        }
        keyboard = MenuKeyboard::new(false);
        check(&mut keyboard, &rows, key("", "f"), (Some(1), None, None), false, MenuAction::Search(Some(2)));
        check(&mut keyboard, &rows, key("", "."), (Some(2), None, None), false, MenuAction::Pass);
    }

    #[test]
    fn entering_or_leaving_a_submenu_starts_a_new_search() {
        let rows = [row("Mute", 0), row("Mark", 4), row("More", 12)];
        let child = [row("Rename", 4)];
        let mut plain = MenuKeyboard::new(false);
        check(&mut plain, &rows, key("", "m"), (None, None, None), false, MenuAction::Search(Some(0)));
        let mut nested = MenuKeyboard::new(true);
        for (rows, key, selected, parent, action) in [
            (&rows[..], key("", "m"), None, None, MenuAction::Search(Some(1))),
            (&rows, key("right", ""), Some(1), None, MenuAction::Consume),
            (&rows, key("", "o"), Some(1), None, MenuAction::Search(Some(2))),
            (&rows, key("right", ""), Some(2), None, MenuAction::Activate(2)),
            (&child, key("", "r"), Some(0), Some(2), MenuAction::Search(Some(0))),
            (&child, key("left", ""), Some(0), Some(2), MenuAction::Back(2)),
            (&rows, key("", "m"), Some(2), None, MenuAction::Search(Some(1))),
        ] {
            check(&mut nested, rows, key, (selected, None, parent), false, action);
        }
    }

    #[test]
    fn a_pause_in_typing_starts_a_new_search() {
        let rows = ["Cut", "Copy", "Paste", "Paste as Text"].map(|title| row(title, 4));
        let mut keyboard = MenuKeyboard::new(true);
        for (text, time, action) in [
            ("c", 10., MenuAction::Search(Some(0))),
            ("o", 10.25, MenuAction::Search(Some(1))),
            ("p", 10.5, MenuAction::Search(Some(1))),
            ("p", 10.75, MenuAction::Search(None)),
            ("p", 11.25, MenuAction::Search(Some(2))),
            ("paste", 12., MenuAction::Search(Some(2))),
            (" ", 12.125, MenuAction::Search(Some(3))),
            ("a", 12.25, MenuAction::Search(Some(3))),
            (" ", 13., MenuAction::Consume),
            (".", 13., MenuAction::Pass),
            ("c", 13., MenuAction::Search(Some(0))),
        ] {
            assert_eq!(keyboard.type_text(&UnicodeMenuText, text, time, &rows, None).unwrap(), action, "{text} at {time}");
        }
    }

    #[test]
    fn return_runs_the_selected_row_and_is_never_passed_on() {
        let rows = [row("Copy", 4), row("Paste", 0), MenuEntry { equivalent: "⌘↩", ..row("Send", 4) }];
        let mut keyboard = MenuKeyboard::new(false);
        for (key, selected, action) in [
            (key("return", "\r"), Some(0), MenuAction::Activate(0)),
            (key("return", "\r"), Some(1), MenuAction::Consume),
            (key("return", "\r"), None, MenuAction::Consume),
            (command("return", "\r"), Some(0), MenuAction::Activate(2)),
            (MenuKey { repeat: true, ..command("return", "\r") }, Some(0), MenuAction::Consume),
            (MenuKey { return_flags: None, ..key("return", "\r") }, Some(0), MenuAction::Consume),
        ] {
            check(&mut keyboard, &rows, key, (selected, None, None), false, action);
        }
    }

    #[test]
    fn shortcuts_run_before_the_search_and_other_command_keys_pass() {
        let mut keyboard = MenuKeyboard::new(false);
        for (key, action) in [
            (MenuKey { shortcut: Some("⌘C"), ..command("", "c") }, MenuAction::Shortcut("⌘C")),
            (command("", "c"), MenuAction::Pass),
            (key("home", ""), MenuAction::Pass),
            (key("", "c"), MenuAction::Search(Some(0))),
        ] {
            check(&mut keyboard, &[row("Copy", 4)], key, (None, None, None), false, action);
        }
    }
}

use loom_motion::{Point as MenuPoint, Rect as MenuRect, Size as MenuSize};

#[cfg(test)]
mod return_key_tests {
    use super::*;
    use loom_runtime::controls::{
        keyboard::{COMMAND, CONTROL, OPTION, SHIFT},
        menu::{MenuAction, MenuKey, MenuKeyboard, UnicodeMenuText},
    };

    type Row<'a> = (u8, &'a str, &'a str);

    fn pressed(
        characters: &str,
        prefix: &str,
        repeated: bool,
        rows: &[Row<'_>],
        selected: isize,
    ) -> Option<isize> {
        let rows: Vec<_> = rows
            .iter()
            .map(|&(bits, searchable, equivalent)| MenuEntry { searchable, equivalent, ..item(bits) })
            .collect();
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
        let key = MenuKey {
            name: "return",
            characters,
            flags: if prefix.contains('⌘') { COMMAND } else { 0 },
            repeat: repeated,
            return_flags: Some(modifiers),
            shortcut: None,
        };
        let selected = usize::try_from(selected).ok();
        match MenuKeyboard::new(false).press(&UnicodeMenuText, key, &rows, selected, None, None, false) {
            Ok(MenuAction::Activate(row)) => Some(row as isize),
            _ => None,
        }
    }

    #[test]
    fn return_and_keypad_enter_find_the_same_explicit_target() {
        for characters in ["\r", "\u{3}"] {
            for label in ["⇧⌘↩", "⇧⌘⌤"] {
                let rows = [(4, "Ordinary", ""), (4, "Silent", label)];
                assert_eq!(pressed(characters, "⇧⌘", false, &rows, 0), Some(1));
            }
        }
    }

    #[test]
    fn additional_modifiers_do_not_match_or_activate_the_selected_row() {
        let rows = [(4, "Ordinary", ""), (4, "Silent", "⇧⌘↩")];
        for prefix in ["", "⌘", "⇧", "⌥⌘", "⌥⇧⌘", "⌃⇧⌘"] {
            let expected = prefix.is_empty().then_some(0);
            assert_eq!(pressed("\r", prefix, false, &rows, 0), expected, "{prefix}");
        }
    }

    #[test]
    fn disabled_separator_inert_and_submenu_entries_cannot_be_shortcut_targets() {
        let rows = [
            (0, "Disabled", "⇧⌘↩"),
            (5, "Separator", "⇧⌘↩"),
            (6, "Inert", "⇧⌘↩"),
            (12, "Submenu", "⇧⌘↩"),
            (12, "Lazy", "⇧⌘↩"),
            (4, "Silent", "⇧⌘↩"),
        ];
        assert_eq!(pressed("\r", "⇧⌘", false, &rows, 0), Some(5));
        assert_eq!(pressed("\r", "⇧⌘", false, &rows[..5], 3), None);
    }

    #[test]
    fn first_eligible_duplicate_wins() {
        let rows = [(4, "First", "⇧⌘↩"), (4, "Second", "⇧⌘↩")];
        assert_eq!(pressed("\r", "⇧⌘", false, &rows, 1), Some(0));
    }

    #[test]
    fn repeated_shortcut_cannot_fall_through_to_selection() {
        let rows = [(4, "Ordinary", ""), (4, "Silent", "⇧⌘↩")];
        assert_eq!(pressed("\r", "⇧⌘", true, &rows, 0), None);
        assert_eq!(pressed("\u{3}", "⌥⌘", true, &rows, 0), None);
    }

    #[test]
    fn plain_return_retains_selection_and_submenu_navigation() {
        let rows = [(4, "Ordinary", ""), (12, "Submenu", "")];
        for characters in ["\r", "\u{3}"] {
            assert_eq!(pressed(characters, "", false, &rows, 0), Some(0));
            assert_eq!(pressed(characters, "", false, &rows, 1), Some(1));
            assert_eq!(pressed(characters, "", false, &rows, -1), None);
            assert_eq!(pressed(characters, "", false, &rows, 8), None);
        }
    }

    #[test]
    fn unmodified_explicit_return_still_overrides_selection() {
        let rows = [(4, "Ordinary", ""), (4, "Default", "↩")];
        assert_eq!(pressed("\r", "", false, &rows, 0), Some(1));
        assert_eq!(pressed("\r", "", true, &rows, 0), None);
    }
}

impl ControlRect {
    pub fn menu_rect(self) -> MenuRect {
        MenuRect::new(self.x, self.y, self.width, self.height)
    }
    pub fn menu_size(self) -> MenuSize {
        MenuSize {
            width: self.width,
            height: self.height,
        }
    }
    pub fn menu_point(self) -> MenuPoint {
        MenuPoint {
            x: self.x,
            y: self.y,
        }
    }
    pub fn optional(self) -> Option<MenuRect> {
        (!self.width.is_nan()).then(|| self.menu_rect())
    }
}

impl From<MenuRect> for ControlRect {
    fn from(r: MenuRect) -> Self {
        Self {
            x: r.origin.x,
            y: r.origin.y,
            width: r.size.width,
            height: r.size.height,
        }
    }
}

impl From<MenuPoint> for ControlRect {
    fn from(p: MenuPoint) -> Self {
        Self {
            x: p.x,
            y: p.y,
            ..Default::default()
        }
    }
}

#[repr(C)]
#[derive(Default)]
pub struct HitRow {
    pub(crate) hovered: isize,
    pub(crate) highlighted: isize,
    stop: bool,
}

impl HitRow {
    pub const EMPTY: Self = Self {
        hovered: -1,
        highlighted: -1,
        stop: false,
    };
}

pub fn live_rows(page: u64, bits: impl IntoIterator<Item = u8>, x: f64, y: f64, highlight: bool) -> HitRow {
    let entries: Vec<_> = bits.into_iter().map(entry).collect();
    let Some(result) = crate::page::menu_rows(page, &entries, Point { x, y }, highlight) else {
        return HitRow::EMPTY;
    };
    HitRow {
        hovered: result.hovered.map_or(-1, |i| i as isize),
        highlighted: result.highlighted.map_or(-1, |i| i as isize),
        stop: result.hovered.is_some() && (!highlight || result.highlighted.is_some()),
    }
}

#[test]
fn hits_and_highlights_only_the_named_menu_rows_on_the_live_page() {
    let page = crate::page::motion_tests::test_page(
        r#"ZStack { Rect().frame(width: 80, height: 80).id("menu.1") }"#,
    );
    let hovered = |x: f64, y: f64| live_rows(page, [0, 4], x, y, true).hovered;
    assert_eq!([hovered(170., 640.), hovered(249.999, 719.999)], [1; 2]);
    assert_eq!([hovered(169.999, 660.), hovered(250., 660.)], [-1; 2]);
    assert_eq!([hovered(210., 639.999), hovered(210., 720.)], [-1; 2]);
    let at = |dx: f64, flags: u8| live_rows(page, [0, flags], 170. + dx, 660., true);
    assert_eq!(at(1., 4).hovered, 1);
    assert_eq!(at(1., 4).highlighted, -1);
    assert_eq!(at(10., 4).highlighted, 1);
    assert_eq!(at(10., 2).hovered, -1);
    assert_eq!(at(10., 1).hovered, -1);
    assert_eq!(at(81., 4).hovered, -1);
    assert!(crate::free(page));
    assert_eq!(at(10., 4).hovered, -1);
}

#[test]
fn the_rows_of_a_menu_are_those_of_the_alternative_that_fits_now() {
    use crate::{Environment, Input, Opening, Trust, View, command_page, open_page};
    use crate::page::motion_tests::test_document;

    let bytes = test_document(r#"
        ViewThatFits {
            VStack { Rect().frame(width: 20, height: 20).offset(x: 30, y: 0).id("menu.0") }.frame(width: 50, height: 20, alignment: .topLeading)
            VStack { Rect().frame(width: 20, height: 20).id("menu.0") }
        }
    "#);
    let view = View {
        size: [50., 20.], scale: 1., now: 0., is_dark: false, is_right_to_left: false, is_fixture: true, is_capturing: false,
        is_active: true, is_key: true, reduces_transparency: false, reduces_motion: false, blurs: true, is_spoken: false, forbids_selection: false,
    };
    let (page, _) = open_page(Opening {
        bytes: &bytes, trust: Trust::App, state: &[], functions: &[], environment: Environment::new(&[], &[]).unwrap(),
        view, sounds: Some(None), fonts: &[],
    }).unwrap();
    let hovered = |width: f64| {
        View { size: [width, 20.], ..view }.with(|settings| {
            command_page(page, &[Input::Text("render"), settings, Input::List(&[])]).unwrap();
        });
        live_rows(page, [4], 10., 10., false).hovered
    };
    assert_eq!([hovered(50.), hovered(20.), hovered(50.)], [-1, 0, -1]);
    assert!(crate::free(page));
}

#[test]
fn the_live_page_gives_the_frame_of_a_menu_row() {
    let page = crate::page::motion_tests::test_page(
        r#"ZStack { Rect().frame(width: 80, height: 60).id("menu.4") }"#,
    );
    let at = |x: f64, y: f64| live_rows(page, [4; 5], x, y, false).hovered;
    assert_eq!([at(170., 650.), at(249.999, 709.999)], [4; 2]);
    assert_eq!([at(169.999, 680.), at(250., 680.)], [-1; 2]);
    assert_eq!([at(210., 649.999), at(210., 710.)], [-1; 2]);
    assert!(crate::free(page));
    assert_eq!(at(210., 680.), -1);
}

#[test]
fn menu_pointer_rows_keep_entry_order_and_the_first_duplicate() {
    use crate::{Environment, Input, Opening, Trust, View, command_page, open_page};
    use crate::page::motion_tests::{rect, test_document};

    let bytes = test_document(r#"
        ZStack(alignment: .topLeading) {
            Rect().frame(width: 26, height: 24).background(.surface).offset(x: 55, y: 30).id("menu.2")
            Rect().frame(width: 56, height: 30).background(.surface).offset(x: 0, y: 30).id("menu.2")
            Rect().frame(width: 35, height: 24).background(.surface).offset(x: 8, y: 32).id("menu.3")
            Rect().frame(width: 31, height: 25).background(.surface).offset(x: 12, y: 35).id("menu.1")
            Rect().frame(width: 32, height: 21).background(.surface).id("menu.0")
            Rect().frame(width: 32, height: 8).background(.surface).offset(x: 55, y: 65).id("menu.4")
        }.fillWidth().fillHeight()
    "#);
    let view = View {
        size: [120., 100.], scale: 1., now: 0., is_dark: false, is_right_to_left: false, is_fixture: true, is_capturing: false,
        is_active: true, is_key: true, reduces_transparency: false, reduces_motion: false, blurs: true, is_spoken: false, forbids_selection: false,
    };
    let (page, _) = open_page(Opening {
        bytes: &bytes, trust: Trust::App, state: &[], functions: &[], environment: Environment::new(&[], &[]).unwrap(),
        view, sounds: Some(None), fonts: &[],
    }).unwrap();
    view.with(|settings| {
        command_page(page, &[Input::Text("render"), settings, Input::List(&[])]).unwrap();
    });

    let hit = |x: f64, y: f64, highlight: bool| {
        let hit = live_rows(page, [4, 0, 4, 6, 5], x, y, highlight);
        (index(hit.hovered), index(hit.highlighted))
    };
    let (first, disabled, duplicate) = (rect(page, "menu.0"), rect(page, "menu.1"), rect(page, "menu.2"));
    let frames = [first, disabled, duplicate].map(|f| MenuRect::new(f.x, f.y, f.width, f.height));
    let reference = |x: f64, y: f64, highlight: bool| {
        let point = MenuPoint { x, y };
        frames.iter().position(|&frame| {
            let frame = if highlight { frame.inset(5., 1.) } else { frame };
            frame.contains(point)
        })
    };

    assert_eq!(hit(15., 42., true).0, Some(1));
    assert_eq!(hit(65., 42., true).0, Some(2));
    assert_eq!(hit(3., 42., true).0, None);
    assert_eq!(hit(64., 69., true).0, None);
    assert_eq!(hit(12., 25., true).0, None);
    assert_eq!(hit(2., 8., true), (Some(0), None));

    for y in 0..75 {
        for x in 0..95 {
            let (x, y) = (f64::from(x), f64::from(y));
            let both = hit(x, y, true);
            let hover = hit(x, y, false);
            assert_eq!(both.0, reference(x, y, false), "hover at ({x}, {y})");
            assert_eq!(both.1, reference(x, y, true), "highlight at ({x}, {y})");
            assert_eq!(hover.0, both.0, "hover-only at ({x}, {y})");
            assert_eq!(hover.1, None, "no highlight at ({x}, {y})");
        }
    }
    assert!(crate::free(page));
}

#[cfg(test)]
mod placement_tests {
    use super::*;
    use loom_motion::menu::{INSET, Place};

    fn menu(width: f64, height: f64) -> Place {
        let absent = MenuRect::new(0., 0., f64::NAN, 0.);
        Place {
            shown: absent,
            row: absent,
            button: absent,
            source: absent,
            parent: absent,
            owner: absent,
            screen: absent,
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
            rtl: false,
            outer: false,
        }
    }

    #[test]
    fn sizing_and_pointer_insets() {
        use crate::page::motion_tests::test_document;
        use crate::{Environment, Opening, Trust, View, open_page};

        let sizing = place(menu(50., 100.), 100., 120., 400., 300., false, &[80., 0.]);
        assert!(sizing.scrolls);
        assert_eq!(sizing.content, MenuSize { width: 100., height: 80. });
        assert_eq!(sizing.frame.size, MenuSize { width: 140., height: 120. });
        for (width, expected) in [(350., 150.), (f64::INFINITY, 500.), (0., 500.)] {
            let wide = place(menu(500., 40.), 100., 600., width, 900., false, &[]);
            assert_eq!(wide.content.width, expected);
        }

        let bytes = test_document(r#"Rect().fillWidth().fillHeight().id("menu.0")"#);
        let view = View {
            size: [50., 100.], scale: 1., now: 0., is_dark: false, is_right_to_left: false, is_fixture: true,
            is_capturing: false, is_active: true, is_key: true, reduces_transparency: false, reduces_motion: false,
            blurs: true, is_spoken: false, forbids_selection: false,
        };
        let (page, _) = open_page(Opening {
            bytes: &bytes, trust: Trust::App, state: &[], functions: &[], environment: Environment::new(&[], &[]).unwrap(),
            view, sounds: Some(None), fonts: &[],
        }).unwrap();
        view.with(|settings| {
            crate::command_page(page, &[crate::Input::Text("render"), settings, crate::Input::List(&[])]).unwrap();
        });
        let hit = live_rows(page, [4], 4., 10., true);
        assert_eq!((hit.hovered, hit.highlighted), (0, -1));
        assert!(crate::free(page));
    }

    #[test]
    fn overlay_opens_at_the_pointer_and_fits_the_window() {
        let window = MenuRect::new(0., -400., 600., 400.);
        let open = |x, y: f64, stays, rows| {
            let request = Place {
                trigger: MenuPoint { x, y: -y },
                owner: window,
                screen: window,
                stays,
                ..menu(160., rows * 28.)
            };
            place(request, 100., 600., 600., 400., true, &[]).frame.inset(INSET, INSET)
        };
        assert_eq!(open(40., 50., false, 3.), MenuRect::new(42., -134., 160., 84.));
        let low = open(590., 395., false, 3.);
        assert!(low.min_x() >= 0. && low.max_x() <= 600.);
        assert!(low.min_y() >= -400. && low.max_y() <= 0.);
        let fixed = open(590., 395., true, 3.);
        assert_eq!((fixed.max_x(), -fixed.min_y()), (596., 396.));
        assert_eq!(open(40., 50., false, 40.).height(), 360.);
    }

    #[test]
    fn overlay_stays_inside_a_narrow_window_at_every_trigger() {
        let window = MenuRect::new(0., -500., 380., 500.);
        for x in (5..=375).step_by(10) {
            let request = Place {
                trigger: MenuPoint { x: f64::from(x), y: -100. },
                owner: window,
                screen: window,
                ..menu(240., 84.)
            };
            let panel = place(request, 100., 600., 380., 500., true, &[]).frame.inset(INSET, INSET);
            assert!(panel.min_x() >= 0. && panel.max_x() <= 380., "{x}: {panel:?}");
            assert!(panel.min_y() >= -500. && panel.max_y() <= 0., "{x}: {panel:?}");
        }
    }
}
