use super::{Node, Style, Value, Values};
use loom_runtime::display::GlassStyle;

const DARK: u32 = 1;
const APPEARANCE: u32 = 2;
const BLUR: u32 = 4;
const PRIVATE: u32 = 8;
const CLIP: u32 = 16;
const CUSTOM: u32 = 32;
const NO_SHADOW: u32 = 64;
const NO_BORDER: u32 = 128;
const BAKED: u32 = 256;
pub(super) const TINT: u32 = 512;
pub(super) const TIER: u32 = 11;
pub(super) const BLENDS: u32 = 1 << 13;
pub(super) const MATERIAL: u32 = 1 << 14;
const HOSTED: u32 = 1 << 15;
const KEEP: u32 = 1 << 28;
const UNCHANGED: u32 = 1 << 29;
const REPLACE_BLENDING: u32 = 1 << 30;
const RESIZE_TIERS: u32 = 1 << 30;
const LIMIT: u32 = 8;

const FOLLOWS_WINDOW: u32 = 2;
const BEHIND_WINDOW: u32 = 4;
const LAYER_CORNERS: u32 = 8;
const LAYER_MASK: u32 = 16;
const STANDARD_TINT: u32 = 32;

pub(crate) fn material_variants(flags: u32) -> [u8; 2] {
    const INACTIVE: u8 = 1;
    const BEHIND: u8 = 2;
    let active = if flags & BEHIND_WINDOW != 0 { BEHIND } else { 0 };
    let inactive = if flags & FOLLOWS_WINDOW == 0 {
        active
    } else if active == BEHIND {
        INACTIVE | BEHIND | (BEHIND << 2) | (INACTIVE << 4)
    } else {
        INACTIVE
    };
    [active, inactive]
}

pub(super) fn material(style: &mut Style, backdrop: Value, values: Values<'_>, theme_dark: bool, tint: [f64; 4]) {
    style.flags |= MATERIAL;
    let Value::Record(id) = backdrop else { return };
    let Ok((keys, fields)) = values.record(id) else { return };
    let mut dark = theme_dark;
    let mut explicit = false;
    for (&key, &field) in keys.iter().zip(fields) {
        let text = || match field {
            Value::String(id) => values.string(id).ok(),
            _ => None,
        };
        match values.string(key) {
            Ok("appearance") => dark = match text() {
                Some("dark") => true,
                Some("light") => false,
                _ => theme_dark,
            },
            Ok("followsWindow") if values.truth(field).unwrap_or(false) => style.flags |= FOLLOWS_WINDOW,
            Ok("blending") if text() == Some("behindWindow") => style.flags |= BEHIND_WINDOW,
            Ok("tint") => explicit = field != Value::Null,
            Ok("edge") => match text() {
                Some("layer") => style.flags |= LAYER_CORNERS | LAYER_MASK,
                Some("material") => style.flags |= LAYER_CORNERS,
                _ => {}
            },
            _ => {}
        }
    }
    if dark { style.flags |= DARK; }
    if explicit || style.flags & BEHIND_WINDOW == 0 && tint[3] > 0. {
        style.flags |= TINT;
        style.color = tint;
        if !explicit { style.flags |= STANDARD_TINT; }
    }
}

pub(super) fn configure(style: &mut Style, glass: &GlassStyle, radius: Option<f64>, backdrop: Value, values: Values<'_>, theme: &loom_runtime::display::Theme, hosts_glass: bool) {
    let reuse;
    if let Value::Record(id) = backdrop && let Ok((keys, fields)) = values.record(id) {
        let field = |name| keys.iter().zip(fields).find_map(|(&key, &value)| (values.string(key) == Ok(name)).then_some(value));
        if !matches!(field("material"), Some(Value::String(key)) if values.string(key) == Ok("glass")) {
            style.flags |= MATERIAL;
            return;
        }
        reuse = field("reuse") != Some(Value::Bool(false));
    } else {
        style.flags |= MATERIAL;
        return;
    }
    for (on, flag) in [
        (glass.dark, DARK), (!glass.follows_system, APPEARANCE), (glass.force_blur, BLUR),
        (!reuse, PRIVATE), (glass.clip, CLIP), (glass.custom_tint, CUSTOM), (!glass.shadow, NO_SHADOW),
        (!glass.border, NO_BORDER), (glass.baked, BAKED), (glass.tint.is_some(), TINT),
    ] {
        if on { style.flags |= flag; }
    }
    style.radii[0] = glass.radius.filter(|r| r.is_finite()).or(radius).unwrap_or(16.);
    if glass.baked {
        style.color = glass.baked_fill(theme);
    } else if hosts_glass {
        style.flags |= HOSTED;
        style.color = glass.tint.unwrap_or_default();
    } else {
        style.flags |= TINT;
        style.color = glass.tint.unwrap_or_else(|| {
            let [r, g, b, _] = theme.token("card");
            [r, g, b, glass.strength]
        });
    }
    style.args[5] = if glass.tint.is_some() && !glass.custom_tint { 0.3 } else { glass.strength };
}

pub(crate) fn clip_radius(style: &Style) -> f64 {
    if style.flags & CLIP == 0 { return 0.; }
    style.radii[0].min(style.frame[2].min(style.frame[3]) / 2.)
}

pub(crate) fn template_layout(style: &Style, before: Option<&Style>) -> (bool, [f64; 4]) {
    let side = style.frame[2].min(style.frame[3]);
    let radius = |s: &Style| s.radii[0].min(side / 2.).max(0.);
    let changed = before.is_none_or(|old| old.frame[2..] != style.frame[2..] || radius(old) != radius(style));
    (changed, [radius(style), side * 0.35, -(side / 2.).min(60.), (side / 4.).min(20.)])
}

fn bucket(style: &Style) -> u32 {
    let appearance = if style.flags & APPEARANCE == 0 { 0 } else { 1 + (style.flags & DARK) };
    appearance + if style.flags & BLUR == 0 { 0 } else { 3 }
}

fn live(style: &Style) -> bool {
    style.kind == 40 && style.flags & HOSTED != 0
}

#[derive(Default)]
pub(super) struct Pool {
    parked: Vec<(u32, Spec)>,
    tiers: Vec<(u32, f64)>,
}

#[derive(PartialEq)]
struct Spec {
    flags: u32,
    tint: [f64; 4],
    strength: f64,
    radius: f64,
}

impl Spec {
    fn of(style: &Style) -> Self {
        Self {
            flags: style.flags & (TINT | CUSTOM | NO_SHADOW | NO_BORDER),
            tint: style.color,
            strength: style.args[5],
            radius: style.radii[0],
        }
    }

    fn same_tint(&self, other: &Self) -> bool {
        (self.flags ^ other.flags) & TINT == 0 && self.tint == other.tint
    }
}

impl Pool {
    pub(super) fn retire(&mut self, style: &Style) -> u32 {
        match style.kind {
            super::DISPLACEMENT => 1 << 31,
            super::GLASS_GROUP => (1 << 30) | self.park_tiers(style),
            _ => self.park(style),
        }
    }

    fn park_tiers(&mut self, style: &Style) -> u32 {
        let mut parked = 0;
        for index in 0..style.args[2] as u32 {
            if self.tiers.len() == 16 { break; }
            let mut free = u16::MAX;
            for &(key, _) in &self.tiers { free &= !(1 << (key - 1)); }
            let key = free.trailing_zeros() + 1;
            self.tiers.push((key, style.args[0]));
            parked |= key << (index * 5);
        }
        parked
    }

    fn group(&mut self, old: Option<&Node>, next: &Style) -> u32 {
        let mut flags = 0;
        let mut kept = 0;
        if let Some(last) = old.map(|o| &o.style).filter(|s| s.kind == super::GLASS_GROUP) {
            if last.args[0] == next.args[0] {
                kept = last.args[2] as u32;
                if last.args[1] != next.args[1] || last.frame[3] != next.frame[3] {
                    flags |= RESIZE_TIERS;
                }
            } else {
                flags = self.park_tiers(last) << 15;
            }
        }
        for index in kept..next.args[2] as u32 {
            let Some(at) = self.tiers.iter().rposition(|&(_, spacing)| spacing == next.args[0]) else { break };
            flags |= self.tiers.remove(at).0 << (index * 5);
        }
        flags
    }

    fn park(&mut self, style: &Style) -> u32 {
        if !live(style) || style.flags & PRIVATE != 0 { return 0; }
        let base = bucket(style) * LIMIT + 1;
        let mut free = (1u32 << LIMIT) - 1;
        for &(key, _) in &self.parked {
            if key.wrapping_sub(base) < LIMIT { free &= !(1 << (key - base)); }
        }
        if free == 0 { return 0; }
        let key = base + free.trailing_zeros();
        self.parked.push((key, Spec::of(style)));
        key
    }

    fn take(&mut self, style: &Style) -> u32 {
        if style.flags & PRIVATE != 0 || self.parked.is_empty() { return 0; }
        let spec = Spec::of(style);
        let base = bucket(style) * LIMIT + 1;
        let mut newest = None;
        let mut tinted = None;
        for (i, (key, old)) in self.parked.iter().enumerate().rev() {
            if key.wrapping_sub(base) >= LIMIT { continue; }
            if *old == spec { return self.parked.remove(i).0; }
            if tinted.is_none() && old.same_tint(&spec) { tinted = Some(i); }
            newest.get_or_insert(i);
        }
        tinted.or(newest).map_or(0, |i| self.parked.remove(i).0)
    }

    pub(super) fn prepare(&mut self, old: Option<&Node>, new: &Node) -> u32 {
        let next = &new.style;
        if next.kind == super::GLASS_GROUP { return self.group(old, next); }
        let mut flags = 0;
        if let Some(old) = old.filter(|old| live(&old.style)) {
            let last = &old.style;
            if live(next) && bucket(last) == bucket(next) {
                let same_group = last.radii[3] == next.radii[3] && last.flags >> TIER == next.flags >> TIER;
                let same_size = next.flags & BLENDS != 0 || last.frame[2..] == next.frame[2..];
                let same = same_group && same_size && old.resource == new.resource && old.look == new.look && Spec::of(last) == Spec::of(next);
                return KEEP | if same { UNCHANGED } else { 0 };
            }
            flags |= self.park(last) << 22;
            if last.flags & BLENDS != 0 { flags |= REPLACE_BLENDING; }
        }
        if live(next) { flags |= self.take(next) << 16; }
        flags
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_templates_try_active_then_within_window_in_the_original_order() {
        let attempts = |mut plan: u8| {
            let mut keys = Vec::new();
            loop {
                keys.push((plan & 1 != 0, plan & 2 != 0));
                if plan == 0 { return keys; }
                plan >>= 2;
            }
        };
        let active = (false, false);
        let inactive = (true, false);
        let behind = (false, true);
        let both = (true, true);
        let within = material_variants(FOLLOWS_WINDOW);
        assert_eq!(attempts(within[0]), [active]);
        assert_eq!(attempts(within[1]), [inactive, active]);
        let window = material_variants(FOLLOWS_WINDOW | BEHIND_WINDOW);
        assert_eq!(attempts(window[0]), [behind, active]);
        let order = attempts(window[1]);
        assert_eq!(order, [both, behind, inactive, active]);
        assert_eq!(order.iter().find_map(|&key| (key == inactive).then_some(1)), Some(1));
        assert_eq!(material_variants(0), [within[0]; 2]);
        assert_eq!(material_variants(BEHIND_WINDOW), [window[0]; 2]);
    }

    #[test]
    fn clipping_and_template_changes_use_the_clamped_radius_and_size() {
        let panel = |width, height, radius| {
            let mut style = pane(CLIP, 0., radius).style;
            style.frame = [0., 0., width, height];
            style
        };
        assert_eq!(clip_radius(&panel(20., 40., 18.)), 10.);
        assert_eq!(clip_radius(&panel(20., 40., 3.)), 3.);
        let mut unclipped = panel(20., 40., 18.);
        unclipped.flags &= !CLIP;
        assert_eq!(clip_radius(&unclipped), 0.);
        let mut previous = None;
        for (width, height, radius, changed, expected) in [
            (80., 40., 25., true, 20.), (80., 40., 100., false, 20.),
            (80., 40., -4., true, 0.), (80., 40., 0., false, 0.),
            (90., 40., 0., true, 0.),
        ] {
            let style = panel(width, height, radius);
            let (update, values) = template_layout(&style, previous.as_ref());
            assert_eq!((update, values[0]), (changed, expected));
            previous = Some(style);
        }
        let zero = panel(0., 0., 8.);
        let visible = panel(80., 40., 8.);
        assert_eq!(template_layout(&zero, None), (true, [0.; 4]));
        assert!(!template_layout(&zero, Some(&zero)).0);
        assert_eq!(template_layout(&visible, Some(&zero)), (true, [8., 14., -20., 10.]));
        assert_eq!(template_layout(&zero, Some(&visible)), (true, [0.; 4]));
    }

    #[test]
    fn template_bleed_and_refraction_follow_the_short_side() {
        for (width, height, expected) in [
            (100., 40., [14., 14., -20., 10.]),
            (100., 80., [28., 28., -40., 20.]),
            (100., 20., [7., 7., -10., 5.]),
            (220., 140., [49., 49., -60., 20.]),
            (40., 80., [14., 14., -20., 10.]),
            (300., 200., [70., 70., -60., 20.]),
            (200., 40., [14., 14., -20., 10.]),
        ] {
            let mut style = pane(0, 0., 8.).style;
            style.frame = [0., 0., width, height];
            let (_, [_, bleed, amount, height]) = template_layout(&style, None);
            assert_eq!([bleed, bleed, amount, height], expected);
        }
    }

    fn pane(flags: u32, red: f64, radius: f64) -> Node {
        let mut node = Node::default();
        node.style.kind = 40;
        node.style.flags = flags | TINT | if flags & (MATERIAL | BAKED) == 0 { HOSTED } else { 0 };
        node.style.radii[0] = radius;
        node.style.color = [red, 0., 0., 1.];
        node
    }

    #[test]
    fn parked_panes_prefer_the_last_exact_spec_then_the_last_tint_then_the_newest() {
        let mut pool = Pool::default();
        let red = pane(0, 1., 10.);
        let first = pool.park(&red.style);
        let second = pool.park(&red.style);
        let same_tint = pool.park(&pane(0, 1., 20.).style);
        let newest = pool.park(&pane(0, 0., 10.).style);
        let dark = pool.park(&pane(DARK | APPEARANCE, 1., 10.).style);
        assert_eq!(pool.take(&red.style), second);
        assert_eq!(pool.take(&pane(0, 1., 30.).style), same_tint);
        assert_eq!(pool.take(&pane(0, 0.5, 10.).style), newest);
        assert_eq!(pool.take(&red.style), first);
        assert_eq!(pool.take(&red.style), 0);
        assert_eq!(pool.take(&pane(APPEARANCE, 1., 10.).style), 0);
        assert_eq!(pool.take(&pane(DARK | APPEARANCE, 1., 10.).style), dark);
    }

    #[test]
    fn eight_per_appearance_and_blur_excludes_opted_out_and_baked_glass() {
        let mut pool = Pool::default();
        for appearance in [0, APPEARANCE, DARK | APPEARANCE] {
            for mode in [0, BLUR] {
                let node = pane(appearance | mode, 0., 10.);
                for _ in 0..8 { assert_ne!(pool.park(&node.style), 0); }
                assert_eq!(pool.park(&node.style), 0);
                assert_eq!(pool.take(&pane(appearance | mode | PRIVATE, 0., 10.).style), 0);
            }
        }
        assert_eq!(pool.park(&pane(BAKED, 0., 10.).style), 0);
        assert_eq!(pool.park(&pane(PRIVATE, 0., 10.).style), 0);
        assert_eq!(pool.park(&pane(MATERIAL, 0., 10.).style), 0);
        assert_eq!(pool.parked.len(), 48);
    }

    #[test]
    fn the_current_pane_wins_and_only_blending_panes_defer_a_resize() {
        for flags in [0, PRIVATE, BLENDS] {
            let mut pool = Pool::default();
            let old = pane(flags, 1., 10.);
            let mut next = old.clone();
            assert_eq!(pool.prepare(Some(&old), &next), KEEP | UNCHANGED);
            next.style.frame[2] = 100.;
            assert_eq!(pool.prepare(Some(&old), &next), KEEP | if flags == BLENDS { UNCHANGED } else { 0 });
            next.style.color[1] = 1.;
            assert_eq!(pool.prepare(Some(&old), &next), KEEP);
            next = old.clone();
            next.resource = 1;
            assert_eq!(pool.prepare(Some(&old), &next), KEEP);
            next = old.clone();
            next.style.radii[0] = 11.;
            assert_eq!(pool.prepare(Some(&old), &next), KEEP);
            next = old.clone();
            next.look = 1;
            assert_eq!(pool.prepare(Some(&old), &next), KEEP);
            assert!(pool.parked.is_empty());
        }
    }

    #[test]
    fn a_new_backdrop_replaces_after_creation_only_when_the_old_pane_blends() {
        for flags in [0, BLENDS] {
            let mut pool = Pool::default();
            let old = pane(flags, 1., 10.);
            let new = pane(flags | APPEARANCE | DARK, 0., 20.);
            let next = pool.park(&new.style);
            let replace = pool.prepare(Some(&old), &new);
            assert_eq!((replace >> 16) & 63, next);
            assert_eq!(replace & REPLACE_BLENDING != 0, flags == BLENDS);
            assert_eq!(replace & KEEP, 0);
            assert_eq!(pool.take(&old.style), (replace >> 22) & 63);
            assert!(pool.parked.is_empty());
        }
    }

    #[test]
    fn tier_layout_tracks_the_retained_width_and_current_height_only() {
        let mut pool = Pool::default();
        let mut old = super::super::glass_host(1, 1, 0, super::super::Frame { x: 0., y: 0., width: 200., height: 80. }, 8.);
        old.style.args[2] = 1.;
        let mut next = old.clone();
        next.style.frame[2] = 180.;
        assert_eq!(pool.prepare(Some(&old), &next), 0);
        for (width, height) in [(300., 90.), (340., 90.), (260., 70.), (260., 0.), (0., 0.)] {
            next.style.args[1] = width;
            next.style.frame[3] = height;
            assert_eq!(pool.prepare(Some(&old), &next), RESIZE_TIERS);
            assert_eq!(pool.prepare(Some(&next), &next), 0);
            old = next.clone();
        }
    }

    #[test]
    fn tiers_reuse_the_last_matching_spacing_and_never_park_more_than_sixteen() {
        let mut pool = Pool::default();
        let mut group = Node::default();
        group.style.kind = super::super::GLASS_GROUP;
        group.style.args[2] = 3.;
        let first = pool.park_tiers(&group.style);
        assert_eq!(first, 1 | 2 << 5 | 3 << 10);
        let mut other = group.clone();
        other.style.args[0] = 5.;
        assert_eq!(pool.prepare(None, &other), 0);
        let replace = pool.prepare(Some(&other), &group);
        assert_eq!(replace & 0x7fff, 3 | 2 << 5 | 1 << 10);
        assert_eq!(replace >> 15, 4 | 5 << 5 | 6 << 10);
        assert_eq!(pool.prepare(Some(&other), &other), 0);
        assert_eq!(pool.prepare(None, &other), 6 | 5 << 5 | 4 << 10);
        for _ in 0..5 { assert_ne!(pool.park_tiers(&group.style), 0); }
        assert_eq!(pool.park_tiers(&group.style), 16);
        assert_eq!(pool.park_tiers(&group.style), 0);
        assert_eq!(pool.tiers.len(), 16);
    }
}
