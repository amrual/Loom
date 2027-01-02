use std::borrow::Cow;

use loom_strings::{change_case, characters, emoji_properties, equal};
use loom_text_tools::{Kind, kind};

use super::{
    keyboard::{COMMAND, CONTROL, OPTION, SHIFT},
    search,
};

#[derive(Debug)]
pub struct MenuEntry<'a> {
    pub searchable: &'a str,
    pub equivalent: &'a str,
    pub enabled: bool,
    pub separator: bool,
    pub inert: bool,
    pub submenu: bool,
}

impl MenuEntry<'_> {
    pub(super) fn matches_key(&self, key: &str) -> bool {
        self.selectable() && self.enabled && equal(self.equivalent, key)
    }

    fn selectable(&self) -> bool {
        !self.separator && !self.inert
    }
}

pub fn step(
    entries: &[MenuEntry<'_>],
    selected: Option<usize>,
    forward: bool,
    wrap: bool,
) -> Option<usize> {
    let mut current = selected;
    for _ in entries {
        let next = match (current, forward) {
            (None, true) => Some(0),
            (None, false) => entries.len().checked_sub(1),
            (Some(at), true) => at.checked_add(1),
            (Some(at), false) => at.checked_sub(1),
        };
        current = if let Some(i) = next.filter(|i| *i < entries.len()) {
            Some(i)
        } else if wrap {
            if forward {
                Some(0)
            } else {
                entries.len().checked_sub(1)
            }
        } else {
            return selected;
        };
        let entry = &entries[current?];
        if entry.selectable() && (!wrap || entry.enabled) {
            return current;
        }
    }
    None
}

pub fn equivalent(entries: &[MenuEntry<'_>], key: &str) -> Option<usize> {
    entries
        .iter()
        .rposition(|e| e.matches_key(key))
}

fn return_selection(
    entries: &[MenuEntry<'_>],
    selected: Option<usize>,
    flags: u32,
    repeat: bool,
) -> Option<usize> {
    let mut prefix = String::new();
    for (flag, glyph) in [(CONTROL, '⌃'), (OPTION, '⌥'), (SHIFT, '⇧'), (COMMAND, '⌘')] {
        if flags & flag != 0 {
            prefix.push(glyph);
        }
    }
    if let Some(row) = entries.iter().position(|e| {
        e.enabled
            && e.selectable()
            && !e.submenu
            && matches!(e.equivalent.strip_prefix(&prefix), Some("↩" | "⌤"))
    }) {
        return (!repeat).then_some(row);
    }
    selected.filter(|&i| {
        prefix.is_empty() && !repeat && entries.get(i).is_some_and(|e| e.selectable() && e.enabled)
    })
}

#[derive(Debug, PartialEq, Eq)]
pub enum MenuAction<'a> {
    Pass,
    Consume,
    Close,
    Back(usize),
    Activate(usize),
    Shortcut(&'a str),
    Search(Option<usize>),
    Select(Option<usize>),
}

#[derive(Default, Debug)]
pub struct MenuKey<'a> {
    pub name: &'a str,
    pub characters: &'a str,
    pub flags: u32,
    pub repeat: bool,
    pub return_flags: Option<u32>,
    pub shortcut: Option<&'a str>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MenuTextUnavailable;

pub trait MenuText {
    fn typed<'a>(&self, characters: &'a str) -> Result<&'a str, MenuTextUnavailable>;
    fn find(
        &self,
        entries: &[MenuEntry<'_>],
        query: &str,
        enabled_only: bool,
    ) -> Result<Option<usize>, MenuTextUnavailable>;
}

pub struct AsciiMenuText;
impl MenuText for AsciiMenuText {
    fn typed<'a>(&self, characters: &'a str) -> Result<&'a str, MenuTextUnavailable> {
        if !characters.is_ascii() {
            return Err(MenuTextUnavailable);
        }
        Ok(characters.trim_matches(|c: char| !c.is_ascii_alphanumeric()))
    }
    fn find(
        &self,
        entries: &[MenuEntry<'_>],
        query: &str,
        enabled_only: bool,
    ) -> Result<Option<usize>, MenuTextUnavailable> {
        if !query.is_ascii() {
            return Err(MenuTextUnavailable);
        }
        for (i, e) in entries.iter().enumerate() {
            if !e.selectable() || enabled_only && !e.enabled {
                continue;
            }
            if !e.searchable.is_ascii() {
                return Err(MenuTextUnavailable);
            }
            if e.searchable
                .as_bytes()
                .get(..query.len())
                .is_some_and(|prefix| prefix.eq_ignore_ascii_case(query.as_bytes()))
            {
                return Ok(Some(i));
            }
        }
        Ok(None)
    }
}

pub fn title_without_emoji(title: &str) -> Cow<'_, str> {
    if title.is_ascii() {
        return Cow::Borrowed(title);
    }
    let mut result = String::new();
    let mut copied = 0;
    let mut at = 0;
    for cluster in characters(title) {
        let next = at + cluster.len();
        if !cluster.is_ascii() && cluster.chars().any(|c| emoji_properties(c) & 1 != 0) {
            if copied == 0 {
                result.reserve(title.len());
            }
            result.push_str(&title[copied..at]);
            copied = next;
        }
        at = next;
    }
    if copied == 0 {
        Cow::Borrowed(title)
    } else {
        result.push_str(&title[copied..]);
        Cow::Owned(result)
    }
}

fn searchable_cow(title: &str) -> Cow<'_, str> {
    match title_without_emoji(title) {
        Cow::Borrowed(clean) => change_case::<false>(search::query(clean)),
        Cow::Owned(clean) => Cow::Owned(change_case::<false>(search::query(&clean)).into_owned()),
    }
}

pub fn searchable(title: &str) -> String {
    searchable_cow(title).into_owned()
}

fn plain(letter: &str) -> &str {
    match letter {
        "’" => "'",
        "ς" => "σ",
        _ => letter,
    }
}

fn same(a: &str, b: &str) -> bool {
    equal(plain(a), plain(b))
}

fn starts_with(title: &str, query: &str) -> bool {
    let mut letters = characters(title);
    characters(query).all(|letter| letters.next().is_some_and(|next| same(next, letter)))
}

pub struct UnicodeMenuText;
impl MenuText for UnicodeMenuText {
    fn typed<'a>(&self, characters: &'a str) -> Result<&'a str, MenuTextUnavailable> {
        Ok(characters.trim_matches(|c| kind(c) != Kind::Word))
    }
    fn find(
        &self,
        entries: &[MenuEntry<'_>],
        query: &str,
        enabled_only: bool,
    ) -> Result<Option<usize>, MenuTextUnavailable> {
        let query = change_case::<false>(query);
        Ok(entries.iter().position(|e| {
            e.selectable()
                && (!enabled_only || e.enabled)
                && starts_with(&searchable_cow(e.searchable), &query)
        }))
    }
}

#[derive(Clone, PartialEq)]
pub struct MenuKeyboard {
    submenus: bool,
    query: String,
    typed_at: f64,
}

impl MenuKeyboard {
    pub fn new(submenus: bool) -> Self {
        Self {
            submenus,
            query: String::new(),
            typed_at: f64::NEG_INFINITY,
        }
    }

    pub fn type_text(
        &mut self,
        rules: &impl MenuText,
        text: &str,
        clock: f64,
        entries: &[MenuEntry<'_>],
        selected: Option<usize>,
    ) -> Result<MenuAction<'static>, MenuTextUnavailable> {
        let old_query = (clock - self.typed_at >= 0.3 && !self.query.is_empty())
            .then(|| std::mem::take(&mut self.query));
        let result = self.press(
            rules,
            MenuKey {
                name: if text == " " { "space" } else { "" },
                characters: text,
                ..Default::default()
            },
            entries,
            selected,
            None,
            None,
            false,
        );
        let result = match result {
            Ok(value) => value,
            Err(error) => {
                if let Some(old) = old_query {
                    self.query = old;
                }
                return Err(error);
            }
        };
        if matches!(result, MenuAction::Search(_)) {
            self.typed_at = clock;
        }
        Ok(match result {
            MenuAction::Search(i) => MenuAction::Search(i),
            MenuAction::Consume => MenuAction::Consume,
            _ => MenuAction::Pass,
        })
    }

    pub fn press<'a>(
        &mut self,
        rules: &impl MenuText,
        key: MenuKey<'a>,
        entries: &[MenuEntry<'_>],
        selected: Option<usize>,
        hovered: Option<usize>,
        parent: Option<usize>,
        rtl: bool,
    ) -> Result<MenuAction<'a>, MenuTextUnavailable> {
        if self.submenus {
            if key.name == "escape" || key.name == if rtl { "right" } else { "left" } {
                if let Some(row) = parent {
                    self.query.clear();
                    return Ok(MenuAction::Back(row));
                }
            } else if key.name == "left" || key.name == "right" {
                let Some(row) = selected
                    .or(hovered)
                    .filter(|&i| entries.get(i).is_some_and(|e| e.submenu && e.enabled && e.selectable()))
                else {
                    return Ok(MenuAction::Consume);
                };
                self.query.clear();
                return Ok(MenuAction::Activate(row));
            }
        }
        if key.name == "escape" {
            return Ok(MenuAction::Close);
        }
        if key.name == "return" {
            let Some(row) = key.return_flags.and_then(|f| return_selection(entries, selected, f, key.repeat)) else {
                return Ok(MenuAction::Consume);
            };
            if self.submenus && entries[row].submenu {
                self.query.clear();
            }
            return Ok(MenuAction::Activate(row));
        }
        if let Some(shortcut) = key.shortcut {
            return Ok(MenuAction::Shortcut(shortcut));
        }
        if key.flags & COMMAND == 0 {
            let punctuation = !self.query.is_empty()
                && (key.characters == "’" || matches!(key.characters.as_bytes(), [c] if c.is_ascii_punctuation()));
            let typed = if punctuation {
                key.characters
            } else if key.name == "space" && !self.query.is_empty() {
                " "
            } else {
                rules.typed(key.characters)?
            };
            if !typed.is_empty() {
                let old_len = self.query.len();
                self.query.push_str(typed);
                let query = change_case::<false>(&self.query);
                let lower = change_case::<false>(typed);
                let unit: Vec<_> = characters(&lower).collect();
                let all: Vec<_> = characters(&query).collect();
                let repeats = self.submenus
                    && all.chunks(unit.len()).all(|part| part.len() == unit.len() && part.iter().zip(&unit).all(|(a, b)| same(a, b)));
                let start = selected.filter(|&row| repeats && row < entries.len()).map_or(0, |row| row + 1);
                let search = |query: &str| match rules.find(&entries[start..], query, self.submenus) {
                    Ok(None) if start > 0 => rules.find(entries, query, self.submenus),
                    found => found.map(|row| row.map(|row| start + row)),
                };
                let mut found = search(if repeats { typed } else { &self.query });
                if self.submenus && !repeats && found == Ok(None) {
                    let letter = all.first().copied().unwrap_or_default();
                    let run = all.iter().take_while(|next| same(next, letter)).count();
                    let extra = all[..run.saturating_sub(1)].iter().map(|next| next.len()).sum::<usize>();
                    if extra > 0 {
                        found = search(&query[extra..]);
                    }
                }
                match found {
                    Ok(None) if punctuation => {
                        self.query.truncate(old_len);
                        return Ok(MenuAction::Pass);
                    }
                    Ok(i) => return Ok(MenuAction::Search(i)),
                    Err(error) => {
                        self.query.truncate(old_len);
                        return Err(error);
                    }
                }
            }
        }
        let action = match key.name {
            "space" if key.flags & COMMAND == 0 => MenuAction::Consume,
            "up" | "down" => MenuAction::Select(step(
                entries,
                selected.or(hovered.filter(|_| self.submenus)),
                key.name == "down",
                self.submenus,
            )),
            "home" | "end" if self.submenus => MenuAction::Select(step(entries, None, key.name == "home", true)),
            _ => MenuAction::Pass,
        };
        if matches!(action, MenuAction::Select(_)) {
            self.query.clear();
        }
        Ok(action)
    }
}

pub fn shown(closed: bool, excluded: bool) -> bool {
    !closed && !excluded
}

pub fn is_shown<'a>(
    presenters: impl IntoIterator<Item = Option<(bool, Option<&'a str>)>>,
    excluded: &[&str],
) -> bool {
    presenters
        .into_iter()
        .flatten()
        .any(|(closed, name)| shown(closed, name.is_some_and(|n| excluded.contains(&n))))
}

pub fn visible_bounds(
    better_inside: bool,
    full_screen: bool,
    owner: impl FnOnce() -> crate::model::Frame,
    screen: impl FnOnce() -> crate::model::Frame,
) -> crate::model::Frame {
    if better_inside || full_screen {
        owner()
    } else {
        screen()
    }
}

pub const TITLE_LIMIT: usize = 30;

pub fn title<'a>(
    text: &'a str,
    remove_tail: bool,
    characters: &impl super::characters::Characters,
) -> Result<std::borrow::Cow<'a, str>, super::field::FieldError> {
    use std::borrow::Cow;
    if remove_tail && text.len() > TITLE_LIMIT {
        let mut clusters = super::characters::Clusters::new(characters, text)?;
        let end = clusters
            .by_ref()
            .take(TITLE_LIMIT)
            .map(|(s, _)| s.len())
            .sum::<usize>();
        if end < text.len() {
            return Ok(Cow::Owned(format!("{}…", &text[..end])));
        }
    }
    Ok(Cow::Borrowed(text))
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Equivalent {
    None = 0,
    CmdS = 1,
    CmdC = 2,
    CmdE = 4,
    CmdR = 8,
}
impl Equivalent {
    pub fn pressed(code: u16, characters: &str, flags: u32) -> Self {
        if flags & (COMMAND | SHIFT | OPTION | CONTROL) != COMMAND {
            return Self::None;
        }
        match characters.as_bytes() {
            [b's' | b'S'] => Self::CmdS,
            [b'c' | b'C'] => Self::CmdC,
            [b'e' | b'E'] => Self::CmdE,
            [b'r' | b'R'] => Self::CmdR,
            [33..=126, ..] => Self::None,
            _ if characters.chars().next().and_then(|c| c.to_lowercase().next()).is_some_and(|c| c.is_ascii_graphic()) => Self::None,
            _ => match code {
                1 => Self::CmdS,
                8 => Self::CmdC,
                14 => Self::CmdE,
                15 => Self::CmdR,
                _ => Self::None,
            },
        }
    }

    pub fn named(label: &str) -> Self {
        [Self::CmdS, Self::CmdC, Self::CmdE, Self::CmdR]
            .into_iter()
            .find(|key| key.label() == label)
            .unwrap_or(Self::None)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::None => "",
            Self::CmdS => "⌘S",
            Self::CmdC => "⌘C",
            Self::CmdE => "⌘E",
            Self::CmdR => "⌘R",
        }
    }
}

#[cfg(test)]
mod visibility_tests {
    use super::*;
    use crate::{
        controls::{characters::Characters, field::Grapheme},
        model::Frame,
    };
    use std::borrow::Cow;
    struct Latin;
    impl Characters for Latin {
        fn non_ascii(&self, s: &str) -> Option<Cow<'_, [Grapheme]>> {
            Some(Cow::Owned(
                s.chars()
                    .map(|c| Grapheme {
                        bytes: c.len_utf8(),
                        ..Default::default()
                    })
                    .collect(),
            ))
        }
    }
    fn entry(enabled: bool, separator: bool, inert: bool) -> MenuEntry<'static> {
        MenuEntry {
            searchable: "",
            equivalent: "",
            enabled,
            separator,
            inert,
            submenu: false,
        }
    }
    #[test]
    fn arrows_skip_inert_rows_and_wrap_only_through_enabled_items() {
        let heading = || entry(true, false, true);
        let copy = || entry(true, false, false);
        let separator = || entry(true, true, false);
        let disabled = || entry(false, false, false);
        let entries = [heading(), copy(), separator(), disabled(), copy()];
        assert_eq!(step(&entries, None, true, false), Some(1));
        assert_eq!(step(&entries, Some(1), true, false), Some(3));
        assert_eq!(step(&entries, Some(4), true, false), Some(4));
        assert_eq!(step(&entries, Some(1), false, false), Some(1));
        assert_eq!(step(&entries, Some(1), true, true), Some(4));
        assert_eq!(step(&entries, Some(4), true, true), Some(1));
        assert_eq!(step(&entries, Some(1), false, true), Some(4));
        assert_eq!(step(&[heading(), disabled(), separator()], None, true, true), None);
        assert_eq!(step(&[disabled(), copy()], None, true, true), Some(1));
        assert_eq!(step(&[heading(), copy()], None, true, false), Some(1));
        let ends = [copy(), separator(), disabled(), copy()];
        assert_eq!(step(&ends, None, true, false), Some(0));
        assert_eq!(step(&ends, Some(0), true, false), Some(2));
        assert_eq!(step(&ends, Some(3), true, false), Some(3));
        assert_eq!(step(&ends, None, false, false), Some(3));
        assert_eq!(step(&ends, Some(2), false, false), Some(0));
        assert_eq!(step(&ends, Some(0), false, false), Some(0));
    }
    #[test]
    fn menu_visibility_and_labels() {
        let items = [None, Some((true, None)), Some((false, Some("edit")))];
        assert!(!is_shown(items, &["edit"]));
        assert!(is_shown(items, &[]));
        assert_eq!(
            visible_bounds(false, true, Frame::default, || panic!()),
            Frame::default()
        );
        let name = "é".repeat(30);
        let long = format!("{name}!");
        assert_eq!(title(&long, true, &Latin).unwrap(), format!("{name}…"));
        assert_eq!(title(&long, false, &Latin).unwrap(), long);
        assert_ne!((&name, true), (&name, false));
        assert_eq!(Equivalent::CmdC.label(), "⌘C");
    }

    fn item(searchable: &str, submenu: bool) -> MenuEntry<'_> {
        MenuEntry { searchable, equivalent: "", enabled: true, separator: false, inert: false, submenu }
    }

    #[test]
    fn home_and_end_choose_the_first_and_the_last_row_that_can_be_chosen() {
        let rows = [(true, false, true), (false, false, false), (true, false, false), (true, true, false), (true, false, false), (true, false, false), (false, false, false)];
        let entries = rows.map(|(enabled, separator, inert)| entry(enabled, separator, inert));
        for selected in [None, Some(2), Some(4), Some(5)] {
            for (name, row) in [("home", 2), ("end", 5)] {
                for (submenus, action) in [(true, MenuAction::Select(Some(row))), (false, MenuAction::Pass)] {
                    let key = MenuKey { name, ..Default::default() };
                    let pressed = MenuKeyboard::new(submenus).press(&AsciiMenuText, key, &entries, selected, Some(4), None, false);
                    assert_eq!(pressed.unwrap(), action, "{name} from {selected:?}, submenus={submenus}");
                }
            }
        }
    }

    #[test]
    fn navigating_rows_ends_the_previous_menu_search() {
        let rows = [item("Afghanistan", false), item("Albania", false), item("Azerbaijan", false), item("Zambia", false), item("Zimbabwe", false)];
        for (name, row) in [("down", 1), ("up", 4), ("home", 0), ("end", 4)] {
            let mut kb = MenuKeyboard::new(true);
            assert_eq!(kb.type_text(&UnicodeMenuText, "a", 1., &rows, None), Ok(MenuAction::Search(Some(0))));
            let key = MenuKey { name, ..Default::default() };
            assert_eq!(kb.press(&UnicodeMenuText, key, &rows, Some(0), None, None, false), Ok(MenuAction::Select(Some(row))));
            assert_eq!(kb.type_text(&UnicodeMenuText, "z", 1.1, &rows, Some(row)), Ok(MenuAction::Search(Some(3))), "{name}");
        }
    }

    #[test]
    fn opening_a_submenu_starts_a_fresh_search_before_the_parent_prefix_expires() {
        let parent = [item("Info", false), item("Mute", true)];
        let child = [item("For 1 Hour", false), item("Sound", true)];
        for (rtl, name) in [(false, "right"), (true, "left"), (false, "return"), (true, "return")] {
            let mut kb = MenuKeyboard::new(true);
            let MenuAction::Search(Some(row)) = kb.type_text(&AsciiMenuText, "M", 1., &parent, None).unwrap() else { panic!() };
            assert_eq!(row, 1);
            let key = MenuKey { name, return_flags: (name == "return").then_some(0), ..Default::default() };
            assert_eq!(kb.press(&AsciiMenuText, key, &parent, Some(row), None, None, rtl).unwrap(), MenuAction::Activate(row));
            // A missed search leaves the first action selected for the next Return.
            let MenuAction::Search(sound) = kb.type_text(&AsciiMenuText, "S", 1.1, &child, Some(0)).unwrap() else { panic!() };
            assert_eq!(sound, Some(1), "{name}, rtl={rtl}");
            let enter = MenuKey { name: "return", return_flags: Some(0), ..Default::default() };
            assert_eq!(kb.press(&AsciiMenuText, enter, &child, sound, None, Some(row), rtl).unwrap(), MenuAction::Activate(1));
        }
    }

    #[test]
    fn a_repeated_letter_goes_round_the_rows_that_start_with_it() {
        let rows = [
            item("Delete", false),
            item("Edit", false),
            MenuEntry { enabled: false, ..item("Download", false) },
            item("Draft", false),
            item("Удалить", false),
            item("Ответить", false),
            item("Убрать", false),
        ];
        for pause in [0.1, 1.] {
            for (letter, found) in [("d", [0, 3, 0]), ("у", [4, 6, 4]), ("e", [1, 1, 1])] {
                let (mut kb, mut selected) = (MenuKeyboard::new(true), None);
                for (press, row) in found.into_iter().enumerate() {
                    let action = kb.type_text(&UnicodeMenuText, letter, press as f64 * pause, &rows, selected);
                    assert_eq!(action, Ok(MenuAction::Search(Some(row))), "{letter} {press} {pause}");
                    selected = Some(row);
                }
            }
        }
        let mut kb = MenuKeyboard::new(true);
        for (letter, selected, row) in [("d", None, 0), ("r", Some(0), 3), ("a", Some(3), 3)] {
            assert_eq!(kb.type_text(&UnicodeMenuText, letter, 1., &rows, selected), Ok(MenuAction::Search(Some(row))));
        }
        let mut kb = MenuKeyboard::new(false);
        for clock in [0., 1.] {
            assert_eq!(kb.type_text(&UnicodeMenuText, "d", clock, &rows, Some(0)), Ok(MenuAction::Search(Some(0))));
        }
    }

    #[test]
    fn releasing_shift_does_not_stop_cycling_through_menu_rows() {
        let rows = [item("Copy", false), item("Cut", false), item("Удалить", false), item("Убрать", false)];
        for (upper, lower, first, next) in [("C", "c", 0, 1), ("У", "у", 2, 3)] {
            let mut kb = MenuKeyboard::new(true);
            assert_eq!(kb.type_text(&UnicodeMenuText, upper, 1., &rows, None), Ok(MenuAction::Search(Some(first))));
            assert_eq!(kb.type_text(&UnicodeMenuText, lower, 1.1, &rows, Some(first)), Ok(MenuAction::Search(Some(next))));
        }
    }

    #[test]
    fn typing_after_cycling_extends_the_letter_that_found_the_row() {
        let rows = [item("Copy", false), item("Cut", false), item("Clear", false)];
        let mut kb = MenuKeyboard::new(true);
        for (letter, selected, row) in [("c", None, 0), ("c", Some(0), 1), ("l", Some(1), 2)] {
            assert_eq!(kb.type_text(&UnicodeMenuText, letter, 1., &rows, selected), Ok(MenuAction::Search(Some(row))));
        }
        let rows = [item("Abel", false), item("Aaron", false), item("Archive", false)];
        let mut kb = MenuKeyboard::new(true);
        for (letter, selected, row) in [("a", None, 0), ("a", Some(0), 1), ("r", Some(1), 1)] {
            assert_eq!(kb.type_text(&UnicodeMenuText, letter, 1., &rows, selected), Ok(MenuAction::Search(Some(row))));
        }
    }

    #[test]
    fn return_keeps_the_prefix_when_it_does_not_enter_a_submenu() {
        for (submenus, submenu, flags, equivalent, expected) in [
            (true, true, None, "", MenuAction::Consume),
            (true, true, Some(COMMAND), "", MenuAction::Consume),
            (true, false, Some(0), "", MenuAction::Activate(0)),
            (true, true, Some(0), "↩", MenuAction::Activate(2)),
            (false, true, Some(0), "", MenuAction::Activate(0)),
        ] {
            let mut kb = MenuKeyboard::new(submenus);
            let rows = [item("Mute", submenu), item("More", false), MenuEntry { equivalent, ..item("Open", false) }];
            assert_eq!(kb.type_text(&AsciiMenuText, "M", 1., &rows, None).unwrap(), MenuAction::Search(Some(0)));
            let key = MenuKey { name: "return", return_flags: flags, ..Default::default() };
            assert_eq!(kb.press(&AsciiMenuText, key, &rows, Some(0), None, None, false).unwrap(), expected);
            assert_eq!(kb.type_text(&AsciiMenuText, "O", 1.1, &rows, Some(0)).unwrap(), MenuAction::Search(Some(1)));
        }
    }

    #[test]
    fn return_takes_the_first_enabled_leaf_with_the_same_modifiers() {
        let all = Some(CONTROL | OPTION | SHIFT | COMMAND);
        let rows = [
            MenuEntry { equivalent: "⌃⌥⇧⌘↩", enabled: false, ..item("Unavailable", false) },
            MenuEntry { equivalent: "⌃⌥⇧⌘↩", ..item("More", true) },
            MenuEntry { equivalent: "⌃⌥⇧⌘⌤", ..item("First", false) },
            MenuEntry { equivalent: "⌃⌥⇧⌘↩", ..item("Second", false) },
        ];
        let key = || MenuKey { name: "return", return_flags: all, ..Default::default() };
        let mut kb = MenuKeyboard::new(false);
        assert_eq!(kb.press(&AsciiMenuText, key(), &rows, Some(3), None, None, false).unwrap(), MenuAction::Activate(2));
        assert_eq!(kb.press(&AsciiMenuText, key(), &rows[..1], Some(0), None, None, false).unwrap(), MenuAction::Consume);
    }

    #[test]
    fn arrows_escape_and_command_shortcuts_are_answered() {
        let rows = [item("Reply", false), item("Copy", false)];
        let mut kb = MenuKeyboard::new(false);
        let down = MenuKey { name: "down", ..Default::default() };
        assert_eq!(kb.press(&AsciiMenuText, down, &rows, None, None, None, false).unwrap(), MenuAction::Select(Some(0)));
        let escape = MenuKey { name: "escape", ..Default::default() };
        assert_eq!(kb.press(&AsciiMenuText, escape, &rows, Some(0), None, None, false).unwrap(), MenuAction::Close);
        let copy = MenuKey { characters: "c", flags: COMMAND, shortcut: Some("⌘C"), ..Default::default() };
        assert_eq!(kb.press(&AsciiMenuText, copy, &rows, Some(0), None, None, false).unwrap(), MenuAction::Shortcut("⌘C"));
        let other = MenuKey { characters: "a", flags: COMMAND, ..Default::default() };
        assert_eq!(kb.press(&AsciiMenuText, other, &rows, None, None, None, false).unwrap(), MenuAction::Pass);
    }

    #[test]
    fn arrow_key_does_not_activate_disabled_or_unselectable_submenu() {
        let mut kb = MenuKeyboard::new(true);
        let disabled = [MenuEntry {
            searchable: "More",
            equivalent: "",
            enabled: false,
            separator: false,
            inert: false,
            submenu: true,
        }];
        let inert = [MenuEntry {
            enabled: true,
            inert: true,
            ..disabled[0]
        }];
        let enabled = [MenuEntry {
            enabled: true,
            ..disabled[0]
        }];
        let key = |name| MenuKey { name, ..Default::default() };
        assert_eq!(kb.press(&AsciiMenuText, key("right"), &disabled, None, Some(0), None, false).unwrap(), MenuAction::Consume);
        assert_eq!(kb.press(&AsciiMenuText, key("left"), &disabled, None, Some(0), None, true).unwrap(), MenuAction::Consume);
        assert_eq!(kb.press(&AsciiMenuText, key("right"), &inert, None, Some(0), None, false).unwrap(), MenuAction::Consume);
        assert_eq!(kb.press(&AsciiMenuText, key("right"), &enabled, None, Some(0), None, false).unwrap(), MenuAction::Activate(0));
    }

    #[test]
    fn unicode_menu_text_matches_cyrillic_accents_thai_and_greek() {
        let cyrillic = [item("Ответить", false), item("Копировать", false), item("Удалить", false)];
        assert_eq!(UnicodeMenuText.find(&cyrillic, "к", true), Ok(Some(1)));
        assert_eq!(UnicodeMenuText.find(&cyrillic, "К", false), Ok(Some(1)));
        assert_eq!(UnicodeMenuText.find(&cyrillic, "уд", true), Ok(Some(2)));
        assert_eq!(UnicodeMenuText.find(&cyrillic, "УД", false), Ok(Some(2)));

        let decomposed = [item("E\u{301}cole", false), item("Echo", false)];
        assert_eq!(UnicodeMenuText.find(&decomposed, "é", true), Ok(Some(0)));
        assert_eq!(UnicodeMenuText.find(&decomposed, "É", true), Ok(Some(0)));
        assert_eq!(UnicodeMenuText.find(&decomposed, "e", true), Ok(Some(1)));
        let composed = [item("École", false), item("Echo", false)];
        assert_eq!(UnicodeMenuText.find(&composed, "e\u{301}", true), Ok(Some(0)));
        assert_eq!(UnicodeMenuText.find(&composed, "E\u{301}", true), Ok(Some(0)));

        let thai = [item("\u{e19}\u{e01}", false), item("\u{e19}\u{e49}\u{e33}", false)];
        let mut kb = MenuKeyboard::new(true);
        assert_eq!(kb.type_text(&UnicodeMenuText, "\u{e19}", 1., &thai, None), Ok(MenuAction::Search(Some(0))));
        assert_eq!(kb.type_text(&UnicodeMenuText, "\u{e49}", 1.1, &thai, Some(0)), Ok(MenuAction::Search(None)));
        assert_eq!(kb.type_text(&UnicodeMenuText, "\u{e33}", 1.2, &thai, Some(0)), Ok(MenuAction::Search(Some(1))));

        let greek = [item("Αποδοχή", false), item("Αποστολή", false)];
        assert_eq!(UnicodeMenuText.find(&greek, "ΑΠΟΣ", true), Ok(Some(1)));
        assert_eq!(UnicodeMenuText.find(&greek, "αποδ", true), Ok(Some(0)));
    }

    #[test]
    fn a_hyphen_inside_a_country_name_matches_as_it_does_in_one_text_event() {
        let rows = [item("🇬🇳 Guinea +224", false), item("🇬🇼 Guinea-Bissau +245", false)];
        for parts in [&["Guinea-B"][..], &["G", "u", "i", "n", "e", "a", "-", "B"]] {
            let mut kb = MenuKeyboard::new(true);
            let mut selected = None;
            for part in parts {
                if let MenuAction::Search(Some(row)) = kb.type_text(&UnicodeMenuText, part, 1., &rows, selected).unwrap() {
                    selected = Some(row);
                }
            }
            assert_eq!(selected, Some(1), "{parts:?}");
        }
        let mut kb = MenuKeyboard::new(true);
        assert_eq!(kb.type_text(&UnicodeMenuText, "-", 1., &rows, None), Ok(MenuAction::Pass));
        assert_eq!(kb.type_text(&UnicodeMenuText, "G", 1., &rows, None), Ok(MenuAction::Search(Some(0))));
        assert_eq!(kb.type_text(&UnicodeMenuText, "-", 1., &rows, Some(0)), Ok(MenuAction::Pass));
        assert_eq!(kb.type_text(&UnicodeMenuText, "u", 1., &rows, Some(0)), Ok(MenuAction::Search(Some(0))));
    }

    #[test]
    fn a_period_in_a_country_abbreviation_extends_a_matching_menu_search() {
        let rows = [item("🇸🇭 St. Helena +290", false), item("🇱🇨 St. Lucia +1", false)];
        for parts in [&["St. L"][..], &["S", "t", ".", " ", "L"]] {
            let mut kb = MenuKeyboard::new(true);
            let mut selected = None;
            for part in parts {
                if let MenuAction::Search(Some(row)) = kb.type_text(&UnicodeMenuText, part, 1., &rows, selected).unwrap() {
                    selected = Some(row);
                }
            }
            assert_eq!(selected, Some(1), "{parts:?}");
        }
        let mut kb = MenuKeyboard::new(true);
        assert_eq!(kb.type_text(&UnicodeMenuText, ".", 1., &rows, None), Ok(MenuAction::Pass));
        assert_eq!(kb.type_text(&UnicodeMenuText, "S", 1., &rows, None), Ok(MenuAction::Search(Some(0))));
        assert_eq!(kb.type_text(&UnicodeMenuText, ".", 1., &rows, Some(0)), Ok(MenuAction::Pass));
        assert_eq!(kb.type_text(&UnicodeMenuText, "t", 1., &rows, Some(0)), Ok(MenuAction::Search(Some(0))));
    }

    #[test]
    fn unicode_menu_text_strips_emoji_and_trims_punctuation() {
        assert_eq!(UnicodeMenuText.typed(" (FoL) "), Ok("FoL"));
        assert_eq!(UnicodeMenuText.typed(" () "), Ok(""));
        assert_eq!(UnicodeMenuText.typed("."), Ok(""));
        assert_eq!(UnicodeMenuText.typed(" "), Ok(""));
        assert_eq!(UnicodeMenuText.typed("«к»"), Ok("к"));
        assert_eq!(UnicodeMenuText.typed(" (e\u{301}) "), Ok("e\u{301}"));
        assert_eq!(UnicodeMenuText.typed(" \u{e49} "), Ok("\u{e49}"));
        assert_eq!(UnicodeMenuText.typed("📁"), Ok(""));

        let folders = [
            MenuEntry { enabled: false, ..item("📁 Folder", false) },
            item("📂 Folder settings", false),
        ];
        assert_eq!(UnicodeMenuText.find(&folders, "FoL", false), Ok(Some(0)));
        assert_eq!(UnicodeMenuText.find(&folders, "FoL", true), Ok(Some(1)));
        assert_eq!(UnicodeMenuText.find(&folders, "settings", false), Ok(None));

        let rows = [
            ("1 hour", "1"),
            ("❤\u{FE0F} Favorites", "fav"),
            ("❤ Loved", "lov"),
            ("⭐\u{FE0F} Starred", "sta"),
            ("🗂 Work", "wor"),
            ("👨\u{200D}👩\u{200D}👧 Family", "fam"),
            ("👍🏽 Liked", "lik"),
            ("🇳🇱 Dutch", "dut"),
            ("🏴\u{E0067}\u{E0062}\u{E0065}\u{E006E}\u{E0067}\u{E007F} English", "eng"),
            ("1\u{FE0F}\u{20E3} Unread", "unr"),
            ("Ⓜ\u{FE0F} Metro", "met"),
            ("\u{200b}Copy", "cop"),
        ];
        let entries: Vec<_> = rows.iter().map(|(t, _)| item(t, false)).collect();
        for (index, (title, keys)) in rows.iter().enumerate() {
            assert_eq!(UnicodeMenuText.find(&entries, keys, true), Ok(Some(index)), "{title}");
            assert!(searchable(title).starts_with(keys), "{title}");
        }
        assert_eq!(title_without_emoji("1 hour").as_ref(), "1 hour");
        assert_eq!(title_without_emoji("📁 Folder").as_ref(), " Folder");
    }

    fn typed(titles: &[&str], keys: &[&str], pause: f64) -> Option<usize> {
        let rows: Vec<_> = titles.iter().map(|title| item(title, false)).collect();
        let (mut kb, mut selected) = (MenuKeyboard::new(true), None);
        for (press, key) in keys.iter().enumerate() {
            let action = kb.type_text(&UnicodeMenuText, key, press as f64 * pause, &rows, selected);
            if let Ok(MenuAction::Search(Some(row))) = action {
                selected = Some(row);
            }
        }
        selected
    }

    #[test]
    fn an_apostrophe_inside_a_name_extends_the_search() {
        let names = ["O'Brien", "O'Connor"];
        for title in [names, ["O’Brien", "O’Connor"]] {
            for keys in [&["O'C"][..], &["O", "'", "C"], &["O’C"], &["O", "’", "C"]] {
                assert_eq!(typed(&title, keys, 0.1), Some(1), "{title:?} {keys:?}");
            }
        }
        assert_eq!(typed(&names, &["O", "'", "'", "C"], 0.1), Some(1));
        assert_eq!(typed(&names, &["O", "'", "C"], 1.), Some(0));
        assert_eq!(typed(&names, &["'", "O"], 0.1), Some(0));
        assert_eq!(typed(&[], &["O", "'"], 0.1), None);
        assert_eq!(typed(&["Olga", "Oscar"], &["O", "'", "s"], 0.1), Some(1));
        let mut rows = [item("O'Connor", false), item("O'Connor", false)];
        rows[0].enabled = false;
        assert_eq!(UnicodeMenuText.find(&rows, "o’c", true), Ok(Some(1)));
    }

    #[test]
    fn a_final_sigma_matches_a_sigma_in_a_menu_search() {
        let names = ["ΝΙΚΟΛΑ", "ΝΙΚΟΣ"];
        for keys in [&["ΝΙΚΟΣ"][..], &["νικος"], &["νικοσ"], &["ν", "ι", "κ", "ο", "ς"]] {
            assert_eq!(typed(&names, keys, 0.1), Some(1), "{keys:?}");
        }
        assert_eq!(typed(&["Σοφία", "Σταύρος"], &["ς", "σ"], 0.1), Some(1));
        assert_eq!(typed(&names, &["ν", "ι", "κ", "ο", "ς"], 1.), Some(0));
        assert_eq!(typed(&[], &["ς"], 0.1), None);
        assert_eq!(typed(&["Irmak", "Işık"], &["I", "ş"], 0.1), Some(1));
        assert_eq!(typed(&["ırmak", "irem"], &["i", "r"], 0.1), Some(1));
        let mut rows = [item("ΝΙΚΟΣ", false), item("ΝΙΚΟΣ", false)];
        rows[0].enabled = false;
        assert_eq!(UnicodeMenuText.find(&rows, "νικος", true), Ok(Some(1)));
    }

    #[test]
    fn the_same_accented_letter_cycles_in_either_unicode_form() {
        let names = ["Éloise", "Émile", "Éric"];
        for keys in [["É", "E\u{301}"], ["E\u{301}", "É"], ["é", "E\u{301}"]] {
            assert_eq!(typed(&names, &keys, 0.1), Some(1), "{keys:?}");
            assert_eq!(typed(&names, &keys, 1.), Some(1), "{keys:?}");
        }
        assert_eq!(typed(&names, &["É", "E\u{301}", "É", "É"], 0.1), Some(0));
        assert_eq!(typed(&names, &["É", "e"], 0.1), Some(0));
        assert_eq!(typed(&[], &["É", "E\u{301}"], 0.1), None);
        assert_eq!(typed(&["Anna", "Alan", "Aaron"], &["a", "a"], 0.1), Some(1));
        assert_eq!(typed(&["ırmak", "irem", "ilk"], &["i", "ı"], 0.1), Some(1));
    }

    #[test]
    fn a_new_letter_after_cycling_extends_one_whole_accented_letter() {
        let names = ["Éloise", "Émile", "Éric"];
        for e in ["É", "E\u{301}"] {
            assert_eq!(typed(&names, &[e, e, "r"], 0.1), Some(2), "{e}");
            assert_eq!(typed(&names, &[e, e, e, "r"], 0.1), Some(2), "{e}");
        }
        assert_eq!(typed(&["İpek", "İlhan", "İrem"], &["İ", "İ", "r"], 0.1), Some(2));
        assert_eq!(typed(&names, &["É", "É", "r"], 1.), Some(1));
        assert_eq!(typed(&names, &["É", "É", "z"], 0.1), Some(1));
        assert_eq!(typed(&[], &["É", "É", "r"], 0.1), None);
        assert_eq!(typed(&["Abel", "Aaron", "Archive"], &["a", "a", "r"], 0.1), Some(1));
    }

    #[test]
    fn mixed_forms_of_a_letter_still_extend_the_search() {
        let names = ["Éloise", "Émile", "Éric"];
        let (one, two) = ("É", "E\u{301}");
        for keys in [
            &[two, one, "r"][..],
            &[one, two, "r"],
            &[one, two, one, "r"],
            &[two, one, two, "r"],
            &[two, two, one, "r"],
            &[one, one, two, "r"],
        ] {
            assert_eq!(typed(&names, keys, 0.1), Some(2), "{keys:?}");
        }
        for keys in [["İ", "I\u{307}", "r"], ["I\u{307}", "İ", "r"]] {
            assert_eq!(typed(&["İpek", "İlhan", "İrem"], &keys, 0.1), Some(2), "{keys:?}");
        }
        assert_eq!(typed(&names, &[two, one, "r"], 1.), Some(1));
        assert_eq!(typed(&[], &[two, one, "r"], 0.1), None);
    }

}
