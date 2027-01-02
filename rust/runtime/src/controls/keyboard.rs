use super::widgets::{Control, Kind};
use crate::model::TableRange;

pub const SHIFT: u32 = 1 << 17;
pub const CONTROL: u32 = 1 << 18;
pub const OPTION: u32 = 1 << 19;
pub const COMMAND: u32 = 1 << 20;
pub const REPEAT: u32 = 1 << 21;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyChord {
    pub key: String,
    pub code: u16,
    pub character: char,
    pub modifiers: u32,
}

impl KeyChord {
    pub fn parse(text: &str) -> Option<Self> {
        let lower = text.to_lowercase();
        let mut parts = lower.split('+').filter(|s| !s.is_empty());
        let key = parts.next_back()?;
        let (code, character) = match key {
            "tab" => (48, '\t'),
            "space" => (49, ' '),
            "return" => (36, '\r'),
            "enter" => (76, '\r'),
            "escape" => (53, '\x1b'),
            "left" => (123, '\u{f702}'),
            "right" => (124, '\u{f703}'),
            "down" => (125, '\u{f701}'),
            "up" => (126, '\u{f700}'),
            "delete" => (51, '\x7f'),
            "pageup" => (116, '\u{f72c}'),
            "pagedown" => (121, '\u{f72d}'),
            "home" => (115, '\u{f729}'),
            "end" => (119, '\u{f72b}'),
            "forwarddelete" => (117, '\u{f728}'),
            _ if key.len() == 1 && key != "_" => {
                let i = "asdfhgzxcv_bqweryt123465_97_80_ou_ip_lj_k____nm".find(key)?;
                (i as u16, key.as_bytes()[0] as char)
            }
            _ => return None,
        };
        let mut modifiers = 0;
        for part in parts {
            modifiers |= match part {
                "shift" => SHIFT,
                "cmd" => COMMAND,
                "ctrl" => CONTROL,
                "option" => OPTION,
                _ => return None,
            };
        }
        Some(Self {
            key: key.into(),
            code,
            character,
            modifiers,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyResult {
    Pass,
    Consume,
    Clear,
    Activate,
    Adjust(i32),
    Select(bool),
}

pub fn focused_key(key: &str, control: Control) -> KeyResult {
    match key {
        "escape" => KeyResult::Clear,
        "space" | "return" | "enter" => {
            let takes = !matches!(
                control.kind,
                Kind::Segments
                    | Kind::Chart
                    | Kind::ChartLegend
                    | Kind::ChartPreview
                    | Kind::PieChart
            );
            if takes && control.can_activate() {
                KeyResult::Activate
            } else {
                KeyResult::Consume
            }
        }
        "left" | "right" if matches!(control.kind, Kind::Slider | Kind::StepSlider) => {
            if control.busy || control.disabled {
                KeyResult::Consume
            } else {
                KeyResult::Adjust(if (key == "right") != control.mirrored {
                    1
                } else {
                    -1
                })
            }
        }
        "home" | "end" if matches!(control.kind, Kind::Slider | Kind::StepSlider) => {
            if control.busy || control.disabled {
                KeyResult::Consume
            } else {
                KeyResult::Adjust(if key == "home" { i32::MIN } else { i32::MAX })
            }
        }
        "up" | "down" if control.kind == Kind::Slider && control.vertical => {
            if control.busy || control.disabled {
                KeyResult::Consume
            } else {
                KeyResult::Adjust(if key == "up" { 1 } else { -1 })
            }
        }
        "left" | "right" if control.kind == Kind::Segments => {
            if control.busy || control.disabled { KeyResult::Consume } else { KeyResult::Select(key == "right") }
        }
        "left" | "right" if control.busy => KeyResult::Consume,
        _ => KeyResult::Pass,
    }
}

pub fn scroll_step(key: &str, back: bool, page: f64, arrows: bool) -> Option<f64> {
    if key.eq_ignore_ascii_case("pageup") {
        Some(-page)
    } else if key.eq_ignore_ascii_case("pagedown") {
        Some(page)
    } else if key.eq_ignore_ascii_case("space") {
        Some(if back { -page } else { page })
    } else if key.eq_ignore_ascii_case("home") {
        Some(-f64::MAX)
    } else if key.eq_ignore_ascii_case("end") {
        Some(f64::MAX)
    } else if arrows && key.eq_ignore_ascii_case("up") {
        Some(-40.)
    } else if arrows && key.eq_ignore_ascii_case("down") {
        Some(40.)
    } else {
        None
    }
}

#[derive(Clone, Copy, Default, Debug)]
pub struct FocusNode {
    pub children: TableRange,
    pub kind: Kind,
    pub interactive: bool,
    pub silent: bool,
    pub disabled: bool,
    pub hidden: bool,
    pub skips_tab: bool,
}

#[derive(Default, Debug)]
pub struct FocusOrder {
    items: Vec<u32>,
    left_out: Vec<(u32, u32)>,
    pending: Vec<Siblings>,
}

#[derive(Debug)]
struct Siblings {
    parent: u32,
    next: u32,
    silent: bool,
}

enum Visit {
    Skip,
    Descend(bool),
    Found,
}

fn walk_focus(
    pending: &mut Vec<Siblings>,
    nodes: &[FocusNode],
    children: &[u32],
    root: u32,
    mut visit: impl FnMut(u32, &FocusNode, bool) -> Visit,
) -> Option<Option<u32>> {
    pending.clear();
    let mut budget = nodes.len().checked_sub(1)?;
    let (mut id, mut silent) = (root, false);
    loop {
        let node = nodes.get(id as usize)?;
        match visit(id, node, silent) {
            Visit::Found => return Some(Some(id)),
            Visit::Skip => {}
            Visit::Descend(inherited) => {
                let kids = node.children.slice(children)?;
                budget = budget.checked_sub(kids.len())?;
                if kids.iter().any(|&child| child <= id) {
                    return None;
                }
                if let Some(&first) = kids.first() {
                    if kids.len() > 1 {
                        pending.push(Siblings { parent: id, next: 1, silent: inherited });
                    }
                    (id, silent) = (first, inherited);
                    continue;
                }
            }
        }
        let Some(group) = pending.last_mut() else { return Some(None) };
        let range = nodes[group.parent as usize].children;
        id = children[range.start as usize + group.next as usize];
        silent = group.silent;
        group.next += 1;
        if group.next == range.count {
            pending.pop();
        }
    }
}

impl FocusOrder {
    pub fn items(&self) -> &[u32] {
        &self.items
    }

    pub fn left_out(&self) -> &[(u32, u32)] {
        &self.left_out
    }

    pub fn rebuild(
        &mut self,
        nodes: &[FocusNode],
        logical_children: &[u32],
        root: u32,
        kept: Option<u32>,
        fields_only: bool,
    ) -> Option<&[u32]> {
        self.items.clear();
        self.left_out.clear();
        walk_focus(&mut self.pending, nodes, logical_children, root, |id, node, silent| {
            if node.hidden || node.skips_tab {
                return Visit::Skip;
            }
            let silent = node.silent || silent;
            if kept == Some(id)
                || !node.disabled
                    && (node.kind == Kind::Field || !silent && !fields_only && node.interactive)
            {
                self.items.push(id);
                if node.kind == Kind::Button && !node.disabled {
                    return Visit::Skip;
                }
            } else {
                self.left_out.push((id, self.items.len() as u32));
            }
            Visit::Descend(silent)
        })?;
        Some(&self.items)
    }

    pub fn step(
        items: &[u32],
        left_out: &[(u32, u32)],
        from: Option<u32>,
        forward: bool,
    ) -> Option<u32> {
        match from.and_then(|id| left_out.iter().find(|place| place.0 == id)) {
            Some(&(_, at)) if !items.is_empty() => {
                let at = at as usize + if forward { 0 } else { items.len() - 1 };
                Some(items[at % items.len()])
            }
            _ => Self::next(items, from, forward),
        }
    }

    pub fn next(items: &[u32], after: Option<u32>, forward: bool) -> Option<u32> {
        let Some(at) = after.and_then(|id| items.iter().position(|x| *x == id)) else {
            return if forward { items.first() } else { items.last() }.copied();
        };
        let next = if forward {
            (at + 1) % items.len()
        } else if at == 0 {
            items.len() - 1
        } else {
            at - 1
        };
        Some(items[next])
    }
}

impl FocusOrder {
    pub fn first_scroll(
        &mut self,
        nodes: &[FocusNode],
        children: &[u32],
        root: u32,
        matches: impl Fn(u32) -> bool,
    ) -> Option<u32> {
        walk_focus(&mut self.pending, nodes, children, root, |id, node, _| {
            if node.hidden {
                Visit::Skip
            } else if matches(id) {
                Visit::Found
            } else {
                Visit::Descend(false)
            }
        })?
    }

    pub fn fields_after(items: &[u32], control: Option<u32>, is_input: bool) -> &[u32] {
        if is_input {
            return &[];
        }
        control
            .and_then(|id| items.iter().position(|&e| e == id))
            .map_or(&[], |i| &items[i + 1..])
    }
}

#[derive(Clone, Copy, Default, Debug)]
pub struct FocusAncestor {
    pub parent: Option<u32>,
    pub layout_parent: Option<u32>,
    pub transparent: bool,
    pub chosen: Option<Option<u32>>,
    pub hidden: bool,
    pub skips_tab: bool,
    pub withheld: bool,
    pub field_id: Option<u32>,
}
pub struct FocusAncestry<'a> {
    pub nodes: &'a [FocusAncestor],
    pub root: u32,
}
impl FocusAncestry<'_> {
    fn chain(&self, id: u32, layout: bool) -> impl Iterator<Item = (u32, &FocusAncestor)> {
        std::iter::successors(Some(id), move |&id| {
            let n = self.nodes.get(id as usize)?;
            if layout { n.layout_parent } else { n.parent }.filter(|&p| p < id)
        })
        .map_while(|id| Some((id, self.nodes.get(id as usize)?)))
    }
    pub fn visible(&self, id: u32, for_tab: bool) -> bool {
        for (child, n) in self.chain(id, false) {
            if n.hidden || for_tab && n.skips_tab {
                return false;
            }
            if child == self.root {
                return true;
            }
            if !n.transparent
                && let Some(owner) = n.layout_parent.and_then(|i| self.nodes.get(i as usize))
                && owner.chosen.is_some_and(|page| page != Some(child))
            {
                return false;
            }
        }
        false
    }
    pub fn selected(&self, id: u32) -> bool {
        self.chain(id, true).all(|(child, n)| {
            n.layout_parent
                .and_then(|p| self.nodes.get(p as usize))
                .is_none_or(|owner| owner.chosen.is_none_or(|page| page == Some(child)))
        })
    }
    pub fn speaks(&self, focused: Option<u32>, row: u32) -> bool {
        let Some(focused) = focused.filter(|&id| id != row) else {
            return false;
        };
        for (id, n) in self.chain(focused, false) {
            if id == row {
                return true;
            }
            if n.hidden || n.withheld {
                return false;
            }
        }
        false
    }
    pub fn withheld(&self, id: u32) -> bool {
        self.chain(id, false).any(|(_, n)| n.hidden || n.withheld)
    }
    pub fn field_id(&self, id: u32) -> Option<u32> {
        self.chain(id, false).find_map(|(_, n)| n.field_id)
    }
}
pub fn reveal_delta(
    frame: crate::model::Frame,
    viewport: crate::model::Frame,
    horizontal: bool,
    top: f64,
    bottom: f64,
) -> Option<f64> {
    let (start, end, low, high) = if horizontal {
        (
            frame.x,
            frame.x + frame.width,
            viewport.x,
            viewport.x + viewport.width,
        )
    } else {
        let top = top.max(0.);
        let bottom = viewport.height - bottom.max(0.);
        let (top, bottom) = if top < bottom {
            (top, bottom)
        } else {
            (0., viewport.height)
        };
        (
            frame.y,
            frame.y + frame.height,
            viewport.y + top,
            viewport.y + bottom,
        )
    };
    if start < low {
        Some(start - low - 8.)
    } else if start > low && end > high {
        Some(super::swift_min(end - high + 8., start - low))
    } else {
        None
    }
}

#[cfg(test)]
mod key_tests {
    use super::*;
    use crate::controls::input_keys::navigation;

    #[test]
    fn wide_focus_lists_keep_one_cursor_and_validate_even_the_last_sibling() {
        let mut nodes = vec![FocusNode { interactive: true, ..FocusNode::default() }; 4097];
        nodes[0] = FocusNode { children: TableRange { start: 0, count: 4096 }, ..FocusNode::default() };
        let mut children = (1..=4096).rev().collect::<Vec<_>>();
        let mut order = FocusOrder::default();
        assert_eq!(order.rebuild(&nodes, &children, 0, None, false), Some(children.as_slice()));
        assert!(order.pending.capacity() < children.len());
        assert_eq!(order.first_scroll(&nodes, &children, 0, |id| id > 0), Some(4096));
        assert_eq!(order.pending.len(), 1);
        children[4095] = 0;
        assert_eq!(order.first_scroll(&nodes, &children, 0, |id| id > 0), None);
        assert_eq!(order.rebuild(&nodes, &children, 0, None, false), None);
    }

    #[test]
    fn focus_resumes_the_outer_silence_and_charges_unvisited_siblings() {
        let mut nodes = [FocusNode::default(); 7];
        nodes[0].children = TableRange { start: 0, count: 3 };
        nodes[1].children = TableRange { start: 3, count: 2 };
        nodes[1].silent = true;
        nodes[2].interactive = true;
        nodes[3].disabled = true;
        nodes[4].interactive = true;
        nodes[5].kind = Kind::Field;
        nodes[6].hidden = true;
        nodes[5].children = TableRange { start: 5, count: 1 };
        let children = [1, 3, 2, 4, 5, 6, 6];
        let mut order = FocusOrder::default();
        assert_eq!(order.rebuild(&nodes, &children, 0, None, false), Some(&[5, 2][..]));
        assert_eq!(order.left_out(), &[(0, 0), (1, 0), (4, 0), (3, 1)]);
        assert_eq!(order.rebuild(&nodes, &children, 0, Some(3), true), Some(&[5, 3][..]));
        nodes[5].children.count = 2;
        assert_eq!(order.rebuild(&nodes, &children, 0, None, false), None);
        assert_eq!(order.first_scroll(&nodes, &children, 0, |id| id == 2), None);
    }

    #[test]
    fn vertical_reveal_falls_back_to_full_viewport_when_insets_leave_no_room() {
        let viewport = crate::model::Frame {
            width: 100.,
            height: 100.,
            ..Default::default()
        };
        let frame = crate::model::Frame {
            y: 55.,
            height: 10.,
            ..Default::default()
        };

        assert_eq!(reveal_delta(frame, viewport, false, 60., 50.), None);

        let frame = crate::model::Frame {
            y: 95.,
            height: 10.,
            ..Default::default()
        };
        assert_eq!(reveal_delta(frame, viewport, false, 60., 50.), Some(13.));
    }

    #[test]
    fn return_activates_and_escape_clears() {
        let button = Control {
            kind: Kind::Button,
            ..Default::default()
        };
        for name in ["space", "return", "enter"] {
            assert_eq!(focused_key(name, button), KeyResult::Activate);
        }
        assert_eq!(focused_key("escape", button), KeyResult::Clear);
        for name in ["tab", "left", "up", "home"] {
            assert_eq!(focused_key(name, button), KeyResult::Pass);
        }
    }
    #[test]
    fn a_disabled_button_and_segments_take_the_key_and_do_nothing() {
        let control = |kind, disabled, busy| Control { kind, disabled, busy, ..Default::default() };
        assert_eq!(focused_key("return", control(Kind::Button, false, false)), KeyResult::Activate);
        assert_eq!(focused_key("return", control(Kind::Button, true, false)), KeyResult::Consume);
        assert_eq!(focused_key("return", control(Kind::Segments, false, false)), KeyResult::Consume);
        for (key, answer) in [("left", KeyResult::Consume), ("right", KeyResult::Consume), ("up", KeyResult::Pass)] {
            assert_eq!(focused_key(key, control(Kind::Button, false, true)), answer, "{key}");
        }
    }
    #[test]
    fn horizontal_keys_follow_slider_direction() {
        for kind in [Kind::Slider, Kind::StepSlider] {
            for mirrored in [false, true] {
                let c = Control {
                    kind,
                    mirrored,
                    ..Default::default()
                };
                let dir = if mirrored { -1 } else { 1 };
                assert_eq!(focused_key("left", c), KeyResult::Adjust(-dir));
                assert_eq!(focused_key("right", c), KeyResult::Adjust(dir));
            }
        }
    }
    #[test]
    fn home_and_end_take_a_slider_to_its_ends() {
        use crate::controls::{step_slider::StepSlider, widgets::Slider};

        for kind in [Kind::Slider, Kind::StepSlider] {
            for (mirrored, vertical) in [(false, false), (true, false), (false, true)] {
                let c = Control { kind, mirrored, vertical, ..Default::default() };
                for (key, end, step) in [("home", -20., 0), ("end", 75., 4)] {
                    let KeyResult::Adjust(direction) = focused_key(key, c) else { panic!("{kind:?} {key}") };
                    for slider in [Slider { min: -20., max: 75., step: Some(10.) }, Slider { min: -20., max: 75., step: None }] {
                        assert_eq!(slider.adjust(10., direction), Some(end));
                        assert_eq!(slider.adjust(end, direction), None);
                    }
                    let mut steps = StepSlider { current: 2, count: 5, ..Default::default() };
                    assert_eq!(steps.step(direction as isize), Some(step));
                    assert_eq!(steps.step(direction as isize), None);
                }
            }
            for c in [Control { kind, busy: true, ..Default::default() }, Control { kind, disabled: true, ..Default::default() }] {
                assert_eq!(focused_key("home", c), KeyResult::Consume);
                assert_eq!(focused_key("end", c), KeyResult::Consume);
            }
        }
    }
    #[test]
    fn only_vertical_sliders_claim_up_and_down() {
        for kind in [Kind::Slider, Kind::StepSlider] {
            let c = Control {
                kind,
                ..Default::default()
            };
            assert_eq!(focused_key("up", c), KeyResult::Pass);
        }
        let c = Control {
            kind: Kind::Slider,
            vertical: true,
            ..Default::default()
        };
        assert_eq!(focused_key("up", c), KeyResult::Adjust(1));
        assert_eq!(focused_key("down", c), KeyResult::Adjust(-1));
    }

    #[test]
    fn named_keys_carry_their_code_and_character() {
        for (name, code, character) in [
            ("return", 36, '\r'), ("enter", 76, '\r'), ("Escape", 53, '\u{1b}'), ("pageUp", 116, '\u{f72c}'),
            ("delete", 51, '\u{7f}'), ("forwardDelete", 117, '\u{f728}'), ("space", 49, ' '), ("tab", 48, '\t'),
        ] {
            let chord = KeyChord::parse(name).unwrap();
            assert_eq!((chord.code, chord.character, chord.modifiers), (code, character, 0), "{name}");
        }
    }

    #[test]
    fn navigation_names_agree_with_their_key_codes() {
        for name in ["left", "right", "up", "down", "escape", "pageUp", "pageDown", "home", "end", "return", "delete", "forwardDelete", "space"] {
            assert_eq!(navigation(KeyChord::parse(name).unwrap().code), Some(name));
        }
    }

    #[test]
    fn characters_sit_on_their_physical_keys() {
        for (key, code) in [("a", 0), ("v", 9), ("b", 11), ("6", 22), ("5", 23), ("0", 29), ("l", 37), ("k", 40), ("m", 46), ("Z", 6)] {
            let chord = KeyChord::parse(key).unwrap();
            assert_eq!((chord.code, chord.character.to_string()), (code, key.to_lowercase()), "{key}");
        }
    }

    #[test]
    fn modifiers_combine_in_any_order() {
        let chord = KeyChord::parse("Ctrl+shift+cmd+option+LEFT").unwrap();
        assert_eq!((chord.modifiers, chord.key.as_str()), (CONTROL | SHIFT | COMMAND | OPTION, "left"));
        let selects_all = KeyChord::parse("shift+cmd+a");
        assert!(selects_all.is_some());
        assert_eq!(selects_all, KeyChord::parse("cmd+shift+A"));
    }

    #[test]
    fn unknown_keys_and_modifiers_are_refused() {
        for name in ["", "+", "_", "cmd+", "cmd+_", "alt+a", "left+a", "backspace", "ctrl-c", "ab", "\u{e9}", "shift+f1"] {
            assert_eq!(KeyChord::parse(name), None, "{name}");
        }
    }
}
