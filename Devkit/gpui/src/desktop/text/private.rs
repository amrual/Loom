use super::*;
use loom_render::motion::{ContentPose, CounterLine, CounterRoll, RollingDigit, segments};

#[derive(Default)]
pub(super) struct Frame {
    current: HashMap<u64, Track>,
    glyphs: Vec<Glyph>,
    blocks: Vec<u32>,
}

#[derive(Default)]
struct Track {
    block: u32,
    text: String,
    line: Option<CounterLine>,
    roll: Option<CounterRoll>,
    digits: Vec<RollingDigit>,
    pieces: HashMap<String, u32>,
}

#[derive(Clone, Copy)]
struct Glyph {
    id: u32,
    x: f32,
    y: f32,
    scale: f32,
    opacity: f32,
    clip: [f32; 4],
}

#[ffi_export]
pub fn loom_text_private_forget(page: u64) {
    STATE.with_borrow_mut(|s| {
        if let Some(frame) = s.private.remove(&page) {
            for track in frame.current.into_values() {
                s.blocks.remove(&track.block);
                for id in track.pieces.into_values() {
                    s.blocks.remove(&id);
                }
            }
        }
    });
}

pub(in crate::desktop) fn forget_freed() {
    let pages: Vec<u64> = STATE.with_borrow(|s| s.private.keys().copied().collect());
    pages.into_iter().filter(|&page| loom_bridge::with_page(page, |_| ()).is_none()).for_each(|page| loom_text_private_forget(page));
}

pub(in crate::desktop) fn place(page: u64, instance: u64, block: u32, text: String) {
    STATE.with_borrow_mut(|s| {
        let frame = s.private.entry(page).or_default();
        if block == 0 {
            if let Some(old) = frame.current.remove(&instance) {
                s.blocks.remove(&old.block);
                for id in old.pieces.values() { s.blocks.remove(id); }
            }
            return;
        }
        let track = frame.current.entry(instance).or_default();
        s.blocks.remove(&track.block);
        (track.block, track.text) = (block, text);
    });
}

fn shape(s: &mut State, system: &WindowTextSystem, base: &Style, text: &str) -> u32 {
    let span = Span {
        range: 0..text.len(),
        style: base.clone(),
    };
    let row = Row {
        range: span.range.clone(),
        cut: None,
    };
    let block = Shaper::new(system, text, &[span]).block(&[row], base, None);
    store(s, Arc::new(block))
}

impl Track {
    fn update(&mut self, line: &Line, now: f64) {
        let text = self.text.as_str();
        let breaks: Vec<_> = GraphemeClusterSegmenter::new().segment_str(text).collect();
        let parts = segments(text, text, &breaks);
        let mut at = 0;
        let mut edges = vec![0.];
        for part in &parts {
            at += part.text.len();
            edges.push(f64::from(line.x(at)));
        }
        let Some(next) = CounterLine::new(parts, edges, 0.) else { return };
        if self.roll.as_ref().is_some_and(|r| !r.is_running(now)) {
            self.roll = None;
        }
        if let Some(old) = self.line.replace(next.clone())
            && old != next
        {
            self.roll.get_or_insert_with(|| CounterRoll::new(old)).change(next, false, now);
        }
    }
}

#[ffi_export]
pub fn loom_text_private_end_frame(page: u64, time: f64, root: bool, leaving: bool) -> bool {
    if root {
        LIVE.set(Some(page));
    }
    loom_bridge::with_page_snapshot(page, |snapshot| STATE.with_borrow_mut(|s| {
        let Some(mut frame) = s.private.remove(&page) else { return false };
        let instances = snapshot.session.instances();
        let layout = snapshot.layout;
        frame.glyphs.clear();
        frame.blocks.clear();
        let mut moves = false;
        for (index, item) in instances.iter().enumerate() {
            let Some(held) = frame.current.get_mut(&item.identity.0) else { continue };
            if item.kind != loom_render::Kind::Text as u8 { continue; }
            let Some(props) = item.properties.slice(snapshot.session.properties()) else { continue };
            let has = |key| props.iter().any(|p| p.key == key && p.action.is_none());
            if !has(244) { continue; }
            let Some(element) = layout.element(index) else { continue };
            if !layout.layout.tree.is_live(element) || layout.is_hidden(element) { continue; }
            let area = layout.text_frame_in_page(element);
            let rolling = layout.text_roll(element);
            let block = held.block;
            let Some(source) = s.blocks.get(&block).cloned() else { continue };
            let Storage::Private(base) = &source.source else { continue };
            let [line] = &source.lines[..] else { continue };
            if held.text.len() > 4800 { continue; }
            let mut pieces = std::mem::take(&mut held.pieces);
            if has(131) {
                held.update(line, time);
                moves |= held.roll.is_some();
            } else {
                held.roll = None;
                held.line = None;
                held.digits.clear();
            }
            let text = held.text.as_str();
            let mut lines = Vec::new();
            let mut isolated = None;
            let mut push = |part: &str, x: f64, advance: f64, pose: ContentPose| {
                let Some(handle) = held
                    .pieces
                    .get(part)
                    .copied()
                    .or_else(|| pieces.remove(part))
                    .or_else(|| {
                        let system = s.system.as_ref()?;
                        let system = isolated.get_or_insert_with(|| private_layout(system));
                        Some(shape(s, system, base, part))
                    })
                else {
                    return;
                };
                held.pieces.insert(part.to_owned(), handle);
                if pose.opacity > 0. {
                    lines.push((handle, x + advance * (1. - pose.scale) * 0.5, pose));
                }
            };
            if let Some(roll) = &held.roll {
                for g in roll.glyphs(time) {
                    push(g.text, g.x, g.advance, g.pose);
                }
            } else if let Some(roll) = rolling
                && let Some(digits) = RollingDigit::all(text, |_| false, roll.turns)
            {
                let mut start = 0;
                for digit in &digits {
                    let left = line.x(digit.byte);
                    let end = digit.byte + 1;
                    let advance = line.x(end) - left;
                    if digit.byte > start {
                        push(&text[start..digit.byte], f64::from(line.x(start)), 0., ContentPose::REST);
                    }
                    for (value, pose) in digit.shown(roll.progress) {
                        push(&value.to_string(), f64::from(left), f64::from(advance), pose);
                    }
                    start = end;
                }
                if start < text.len() {
                    push(&text[start..], f64::from(line.x(start)), 0., ContentPose::REST);
                }
                held.digits = digits;
            } else {
                lines.push((block, 0., ContentPose::REST));
            }
            for id in pieces.into_values() {
                s.blocks.remove(&id);
            }
            let height = source.ascent + source.descent;
            let (copies, mask) = layout.text_effects(element, time);
            let strips = mask.map_or_else(
                || vec![(area, 1.)],
                |(bounds, band)| {
                    loom_render::mask_strips::cut(
                        band,
                        loom_render::geometry::Edges::frame(bounds),
                        layout.layout.scale,
                        [1., bounds.x],
                    )
                },
            );
            for copy in 0..copies.map_or(1, |r| r.count) {
                let [dx, dy] = copies.map_or([0., 0.], |r| r.offset.map(|v| v * f64::from(copy)));
                for (strip, opacity) in &strips {
                    let alpha = opacity * copies.map_or(1., |r| r.opacity(copy));
                    let left = strip.x + dx;
                    let right = left + strip.width;
                    if frame.glyphs.len() + lines.len() > 16384 {
                        break;
                    }
                    let clip = [left as f32, (area.y + dy) as f32, right as f32, (area.y + dy + area.height) as f32];
                    if held.roll.is_some() || !held.digits.is_empty() {
                        frame.blocks.push(block);
                    }
                    for &(id, x, pose) in &lines {
                        frame.blocks.push(id);
                        frame.glyphs.push(Glyph {
                            id,
                            x: (area.x + dx + x) as f32,
                            y: (area.y + dy) as f32 + source.ascent + height * pose.offset as f32,
                            scale: pose.scale as f32,
                            opacity: (alpha * pose.opacity) as f32,
                            clip,
                        });
                    }
                }
            }
        }
        if !leaving {
            frame.current.retain(|_, held| {
                if frame.blocks.contains(&held.block) { return true; }
                s.blocks.remove(&held.block);
                for id in held.pieces.values() { s.blocks.remove(id); }
                false
            });
        }
        s.private.insert(page, frame);
        moves
    })).unwrap_or(false)
}

pub(in crate::desktop) fn holds(page: u64) -> bool {
    STATE.with_borrow(|s| s.private.get(&page).is_some_and(|frame| !frame.current.is_empty()))
}

#[ffi_export]
pub fn loom_text_private_block(page: u64, index: usize) -> u32 {
    STATE.with_borrow(|s| s.private.get(&page)?.blocks.get(index).copied()).unwrap_or(0)
}

#[ffi_export]
pub fn loom_text_private_rolling(page: u64, instance: u64, time: f64) -> bool {
    STATE.with_borrow(|s| {
        s.private.get(&page).and_then(|frame| frame.current.get(&instance))
            .is_some_and(|track| track.roll.as_ref().is_some_and(|roll| roll.is_running(time)))
    })
}

#[ffi_export]
pub fn loom_text_private_roll_matches(page: u64, block: u32, expected: char_p::Ref<'_>) -> bool {
    if !cfg!(feature = "capture") {
        return false;
    }
    STATE
        .with_borrow(|s| {
            let held = s.private.get(&page)?.current.values().find(|track| track.block == block)?;
            Some(
                held.digits
                    .iter()
                    .map(|digit| Some(digit.steps))
                    .eq(expected.to_str().split(',').map(|step| step.parse().ok())),
            )
        })
        .unwrap_or(false)
}

thread_local! {
    pub(in crate::desktop) static LIVE: Cell<Option<u64>> = const { Cell::new(None) };
}

pub(in crate::desktop) fn paint(page: u64, window: &mut Window, cx: &mut App) {
    let draws = STATE.with_borrow(|s| {
        let frame = s.private.get(&page)?;
        frame
            .glyphs
            .iter()
            .map(|g| Some((*g, s.blocks.get(&g.id)?.clone())))
            .collect::<Option<Vec<_>>>()
    });
    let Some(draws) = draws else { return };
    for (glyph, block) in draws {
        let [x, y, r, b] = glyph.clip;
        let bounds = crate::desktop::stage::rect(x, y, r - x, b - y);
        window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
            block.paint(0, glyph.x, glyph.y, glyph.scale, false, glyph.opacity, None, window, cx);
        });
    }
}
