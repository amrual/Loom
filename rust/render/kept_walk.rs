use super::{Canvas, Painter, Picture, even};
use crate::desktop::{
    media,
    stage::{
        replay::{LoomStretch, record, loom_record_end, loom_replay, loom_replay_number},
        retained::MIN_ITEMS,
        runtime_render::{Batch, Error, Surface},
        stage, Shape,
    },
};
use gpui::{Bounds, Pixels, point, px};
use loom_render::{
    drawing::{Command, Effect, MaskKind, Scene, Step},
    planes::Part,
    runtime::{Bindings, KeptRange, Op},
};
use std::{cell::RefCell, ops::Range};

const LONGEST: u8 = 120;

thread_local! {
    static SEEN: RefCell<Option<Vec<[u32; 3]>>> = const { RefCell::new(None) };
}

#[derive(Clone)]
pub(in super::super) struct RowSource {
    pub start: u32,
    pub end: u32,
    pub items_start: u32,
    pub items_end: u32,
    pub alpha: f64,
    pub outer: Option<Bounds<Pixels>>,
    pub wholes: Range<usize>,
}

pub(in super::super) struct RowCapture {
    pub at: usize,
    pub end: usize,
    pub item_start: usize,
    pub row_cuts: Vec<usize>,
    pub handled: bool,
    pub packed: Option<(usize, u32)>,
    pub cut_items: Vec<(u32, u32)>,
    pub cut_positions: Vec<(usize, usize)>,
    pub nested: Vec<RowSource>,
}

impl RowCapture {
    pub(in super::super) fn new(at: usize, end: usize, row_cuts: Vec<usize>) -> Self {
        Self {
            at,
            end,
            item_start: 0,
            row_cuts,
            handled: false,
            packed: None,
            cut_items: Vec::new(),
            cut_positions: Vec::new(),
            nested: Vec::new(),
        }
    }
}

#[derive(Clone)]
struct Row {
    command: u32,
    count: u32,
    look: [f64; 5],
    origin: [f64; 2],
    clip: Bounds<Pixels>,
    stretch: LoomStretch,
    pictures: Range<usize>,
    alphas: Range<usize>,
    cuts: Range<usize>,
    sources: Range<usize>,
    row_len: u32,
    age: u8,
    is_still: bool,
    is_packed: bool,
    has_path: bool,
    is_refused: bool,
}

#[derive(Default)]
pub(in super::super) struct Rows {
    drawn: Option<(Surface, u64)>,
    turn: u64,
    number: u32,
    rows: Vec<Row>,
    pictures: Vec<[u32; 3]>,
    seen: Vec<[u32; 3]>,
    alphas: Vec<(u32, super::super::exit_groups::Alpha)>,
    cuts: Vec<(u32, u32)>,
    sources: Vec<RowSource>,
    kept: Vec<KeptRange>,
    children: Vec<Rows>,
}

impl Rows {
    fn previous(&self, kept: &KeptRange) -> Option<&Row> {
        let at = self.rows.binary_search_by_key(&kept.before, |row| row.command).ok()?;
        self.rows.get(at).filter(|row| row.count == kept.count)
    }

    pub(in super::super) fn clear(&mut self) {
        self.drawn = None;
        self.rows.clear();
        self.pictures.clear();
        self.alphas.clear();
        self.cuts.clear();
        self.sources.clear();
        self.children.clear();
    }

    pub(in super::super) fn kept(&self, index: usize) -> (usize, usize, [u32; 3]) {
        let rows = self.rows.iter().filter(|row| !row.is_refused && row.stretch.end > row.stretch.start).count();
        (rows, self.pictures.len(), self.pictures.get(index).copied().unwrap_or_default())
    }

    #[cfg(test)]
    pub(in super::super) fn replayed(&self) -> usize {
        self.rows.iter().filter(|row| row.age > 0 && !row.is_refused).count()
            + self.children.iter().map(Self::replayed).sum::<usize>()
    }

    #[cfg(test)]
    pub(in super::super) fn recorded(&self, has_path: bool) -> usize {
        self.rows.iter().filter(|row| row.age == 0 && !row.is_refused && row.has_path == has_path).count()
    }
}

pub(in super::super) struct KeptWalk<'a> {
    last: &'a Rows,
    now: Rows,
    depth: usize,
    used: usize,
}

impl<'a> KeptWalk<'a> {
    pub(in super::super) fn new(scene: Option<&Scene>, resources: &dyn Bindings, last: &'a Rows, mut now: Rows, surface: Surface, session: u64, part: Option<Part<'_>>) -> Self {
        now.rows.clear();
        now.pictures.clear();
        now.alphas.clear();
        now.cuts.clear();
        now.sources.clear();
        now.kept.clear();
        now.drawn = Some((surface, session));
        let Some(scene) = scene else {
            now.turn = 0;
            return Self { last, now, depth: 0, used: 0 };
        };
        now.turn = scene.turn();
        now.number = loom_replay_number();
        let is_plain = scene.swap_parts().is_empty()
            && scene.exits.slides.is_empty()
            && scene.exits.samples.is_empty()
            && !scene.exits.sources.iter().any(|source| source.is_unseen);
        if is_plain && last.drawn == now.drawn {
            if last.turn == now.turn {
                now.kept.extend(last.rows.iter().filter_map(|row| {
                    let end = row.command + row.count;
                    (end as usize <= scene.commands.len()
                        && resources.keeps(row.command..end)
                        && !part.is_some_and(|part| part.cuts(row.command as usize..end as usize)))
                        .then_some(KeptRange { first: row.command, before: row.command, count: row.count })
                }));
            } else {
                now.kept.extend(scene.kept_since(last.turn).iter().filter(|kept| resources.keeps(kept.first..kept.first + kept.count) && !part.is_some_and(|part| part.cuts(kept.first as usize..(kept.first + kept.count) as usize))));
            }
        }
        if is_plain && scene.has_rows() {
            let prior = now.kept.len();
            for (row, spans_viewport) in scene.row_candidates(MIN_ITEMS) {
                if part.is_some_and(|part| part.cuts(row.start as usize..row.end as usize)) { continue; }
                let at = now.kept[..prior].partition_point(|k| k.first + k.count <= row.start);
                let mut overlaps = now.kept[at..prior].iter().take_while(|k| k.first < row.end);
                if overlaps.any(|k| !spans_viewport || k.count as usize >= row.len() || last.previous(k).is_some()) { continue; }
                now.kept.push(KeptRange { first: row.start, before: u32::MAX, count: row.end - row.start });
            }
            if now.kept.len() > prior {
                now.kept.sort_unstable_by_key(|k| (k.first, std::cmp::Reverse(k.count), k.before));
                let mut end = 0;
                now.kept.retain(|k| {
                    if k.first < end { return false; }
                    end = k.first + k.count;
                    true
                });
            }
        }
        Self { last, now, depth: 0, used: 0 }
    }

    pub(in super::super) fn first(&self) -> usize {
        self.now.kept.first().map_or(usize::MAX, |kept| kept.first as usize)
    }

    pub(in super::super) fn candidate_end(&self, hosted_depth: usize, at: usize) -> Option<usize> {
        (self.depth == hosted_depth).then(|| self.starting_at(at).0.map(|kept| at + kept.count as usize)).flatten()
    }

    fn starting_at(&self, at: usize) -> (Option<KeptRange>, usize) {
        let from = self.now.kept.partition_point(|kept| (kept.first as usize) < at);
        let found = self.now.kept.get(from).copied().filter(|kept| kept.first as usize == at);
        let next = self.now.kept.get(from + usize::from(found.is_some()));
        (found, next.map_or(usize::MAX, |kept| kept.first as usize))
    }

    pub(in super::super) fn finish(mut self) -> Rows {
        self.now.children.truncate(self.used);
        self.now
    }

    fn child(&mut self, depth: usize, scene: &Scene, resources: &dyn Bindings, part: Option<Part<'_>>) -> Option<Self> {
        if !scene.has_rows() && resources.hosted_pages().is_empty() { return None; }
        let (surface, _) = self.now.drawn?;
        static EMPTY: std::sync::LazyLock<Rows> = std::sync::LazyLock::new(Rows::default);
        let last = self.last.children.get(self.used).unwrap_or(&EMPTY);
        let current = self.now.children.get_mut(self.used).map(std::mem::take).unwrap_or_default();
        let walk = Self::new(Some(scene), resources, last, current, surface, scene.session_id, part);
        Some(Self { depth, ..walk })
    }
}

impl Batch<'_> {
    pub(in super::super) fn hosted_rows<T>(&mut self, scene: &Scene, resources: &dyn Bindings, part: Option<Part<'_>>, draw: impl FnOnce(&mut Self) -> T) -> T {
        let Some(mut parent) = self.kept.take() else { return draw(self) };
        let next = self.next_row;
        self.kept = parent.child(self.hosted_depth, scene, resources, part);
        self.next_row = self.kept.as_ref().map_or(usize::MAX, KeptWalk::first);
        let result = draw(self);
        if let Some(child) = self.kept.take() {
            if let Some(rows) = parent.now.children.get_mut(parent.used) {
                *rows = child.finish();
            } else {
                parent.now.children.push(child.finish());
            }
            parent.used += 1;
        }
        self.kept = Some(parent);
        self.next_row = next;
        result
    }
}

pub(in super::super) fn note(picture: &Picture, is_drawn: bool) {
    SEEN.with_borrow_mut(|seen| {
        if let Some(seen) = seen {
            let tint = picture.tint.unwrap_or(0);
            let stamp = if is_drawn && picture.time == 0. { media::loom_image_keep(picture.handle, tint) } else { 0 };
            seen.push([picture.handle, tint, stamp]);
        }
    });
}

fn repeats(command: &Command) -> bool {
    match command.step {
        Step::Fill { .. } | Step::Shadow { .. } | Step::Border { .. } | Step::Shade { .. } => true,
        Step::Content(op) => !matches!(op, Op::Vector { .. }),
        Step::Group { effect: Effect::Transform(t), .. } => t.a == 1. && t.b == 0. && t.c == 0. && (t.d == 1. || t.d == -1.),
        Step::Group { effect, .. } => matches!(effect, Effect::Clip(_) | Effect::Opacity(_)
            | Effect::Mask { kind: MaskKind::Circle | MaskKind::Capsule | MaskKind::Image, .. }),
        _ => false,
    }
}

fn extras(batch: &Batch<'_>) -> [usize; 11] {
    [
        batch.sources.len(),
        batch.arrivals.len(),
        batch.exit_media.len(),
        batch.exit_blurs.len(),
        batch.exit_drops.len(),
        batch.lenses.len(),
        batch.joined.len(),
        batch.waves.len(),
        batch.stops.len(),
        batch.wholes.len(),
        batch.swapped.len(),
    ]
}

fn spot(commands: &[Command]) -> Option<[f64; 2]> {
    commands.iter().find_map(|command| {
        let frame = match command.step {
            Step::Fill { shell, .. } | Step::Shadow { shell, .. } | Step::Border { shell, .. } | Step::Shade { shell, .. } => shell.frame,
            Step::Group { effect: Effect::Clip(shell), .. } => shell.frame,
            Step::Content(op) => op.frame(),
            _ => return None,
        };
        Some([frame.x, frame.y])
    })
}

impl Painter<'_> {
    pub(super) fn kept_row(&mut self, batch: &mut Batch<'_>, canvas: Canvas, at: usize, limit: usize) -> Result<Option<usize>, Error> {
        let Some((found, next)) = batch.kept.as_ref().filter(|walk| batch.hosted_depth == walk.depth).map(|walk| walk.starting_at(at)) else { return Ok(None) };
        batch.next_row = next;
        let Some(kept) = found else { return Ok(None) };
        let end = at + kept.count as usize;
        let t = canvas.t;
        let look = [t.a, t.b, t.c, t.d, canvas.alpha];
        if end > limit
            || batch.depth > 0
            || batch.marks.depth > 0
            || batch.blend.is_some()
            || batch.bending.is_some()
            || !self.departing.is_empty()
            || self.image_blur.is_some()
            || canvas.flat
            || canvas.mixing
            || canvas.shifted
            || canvas.refused.is_some()
            || !even(t)
        {
            return Ok(None);
        }
        let last = batch.kept.as_ref().unwrap().last;
        let old = last.previous(&kept).filter(|old| old.look == look && old.age < LONGEST);
        if let Some(old) = old.filter(|old| old.is_refused) {
            batch.kept.as_mut().unwrap().now.rows.push(Row { command: kept.first, age: old.age + 1, ..old.clone() });
            return Ok(None);
        }
        let commands = &self.scene.commands[at..end];
        let Some([x, y]) = spot(commands) else { return Ok(None) };
        let origin = <[f64; 2]>::from(t.apply(x, y));
        let Some((clip, scale)) = stage(|s| Some((*s.clips.last()?, f64::from(s.scale)))) else { return Ok(None) };
        let resources = self.frame.resources;
        if !(resources.hosted_pages().is_empty() && resources.hosted_pictures().is_empty() && resources.dust_layers().is_empty() && resources.blinks().is_empty())
            && commands.iter().any(|command| self.frame.has_hosted_content(command.instance))
        {
            return Ok(None);
        }
        let first = batch.kept.as_ref().unwrap().now.pictures.len();
        let mut old = old;
        if !self.scene.masks.is_empty() {
            for command in commands {
                let Step::Group { effect: Effect::Mask { kind: MaskKind::Image, operand, .. }, .. } = command.step else { continue };
                let Some(asset) = resources.mask_image(operand) else { return Ok(None) };
                if asset.time != 0. || media::loom_image_frame_count(asset.handle) != 1 || media::loom_image_duration(asset.handle) > 0. {
                    return Ok(None);
                }
                old = old.filter(|row| {
                    let held = &last.pictures[row.pictures.clone()];
                    !held.is_empty() && held.iter().all(|p| p[0] == asset.handle)
                });
            }
        }
        let has_capture = batch.recording_row.as_ref().is_some_and(|cap| cap.at == at && cap.end == end);
        if let Some(old) = old {
            let pictures = &last.pictures[old.pictures.clone()];
            let [dx, dy] = [0, 1].map(|axis| (origin[axis] - old.origin[axis]) * scale);
            let is_whole = [dx, dy].iter().all(|d| (d - d.round()).abs() < 0.001);
            let is_seen = old.clip == clip && (!old.is_still || dx == 0. && dy == 0.);
            if old.has_path && (dx != 0. || dy != 0.) {
                batch.kept.as_mut().unwrap().now.rows.push(Row { command: kept.first, is_refused: true, ..old.clone() });
                return Ok(None);
            }
            let saved_cuts = &last.cuts[old.cuts.clone()];
            let saved_sources = &last.sources[old.sources.clone()];
            let cuts_match = !has_capture || {
                let cap = batch.recording_row.as_ref().unwrap();
                cap.row_cuts.iter().all(|&c| saved_cuts.binary_search_by_key(&((c - at) as u32), |&(cmd, _)| cmd).is_ok())
                    && self.scene.exits.nested_sources(at + 1..end).all(|s| {
                        let (rs, re) = ((s.start - at) as u32, (s.end - at) as u32);
                        saved_sources.iter().any(|k| k.start == rs && k.end == re)
                    })
            };
            if cuts_match && is_whole && is_seen && pictures.iter().all(|&[id, tint, stamp]| media::loom_image_keep(id, tint) == stamp) {
                let [dx, dy] = [dx, dy].map(|d| (d.round() / scale) as f32);
                let stretch = loom_replay(last.number, old.stretch.start, old.stretch.end, dx, dy);
                if stretch.whole {
                    let saved_alphas = &last.alphas[old.alphas.clone()];
                    let first_alpha = batch.kept.as_ref().unwrap().now.alphas.len();
                    for &(offset, alpha) in saved_alphas {
                        batch.exit_alphas.insert(stretch.start as usize + offset as usize, alpha);
                    }
                    let shift = point(px(dx), px(dy));
                    let shifted_sources: Vec<RowSource> = saved_sources.iter().map(|source| {
                        let outer = source.outer.map(|outer| if outer == old.clip { clip } else { outer + shift });
                        RowSource { outer, wholes: 0..0, ..source.clone() }
                    }).collect();
                    let (first_cut, first_source) = {
                        let now = &mut batch.kept.as_mut().unwrap().now;
                        let first_cut = now.cuts.len();
                        now.cuts.extend_from_slice(saved_cuts);
                        let first_source = now.sources.len();
                        now.sources.extend(shifted_sources.iter().cloned());
                        (first_cut, first_source)
                    };
                    let row = Row {
                        command: kept.first,
                        origin,
                        stretch,
                        pictures: first..first + pictures.len(),
                        alphas: first_alpha..first_alpha + saved_alphas.len(),
                        cuts: first_cut..first_cut + saved_cuts.len(),
                        sources: first_source..first_source + shifted_sources.len(),
                        age: old.age + 1,
                        ..old.clone()
                    };
                    let now = &mut batch.kept.as_mut().unwrap().now;
                    now.pictures.extend_from_slice(pictures);
                    now.alphas.extend_from_slice(saved_alphas);
                    now.rows.push(row);
                    if has_capture {
                        let wholes_now = batch.wholes.len();
                        let cap = batch.recording_row.as_mut().unwrap();
                        cap.handled = true;
                        cap.item_start = stretch.start as usize;
                        if old.is_packed {
                            cap.packed = Some((stretch.start as usize, old.row_len));
                            cap.cut_items = saved_cuts.to_vec();
                        } else {
                            cap.cut_positions = cap.row_cuts.iter().map(|&c| {
                                let i = saved_cuts.binary_search_by_key(&((c - at) as u32), |&(cmd, _)| cmd).unwrap();
                                (stretch.start as usize + saved_cuts[i].1 as usize, wholes_now)
                            }).collect();
                        }
                        cap.nested = shifted_sources;
                    }
                    batch.spend(commands.len())?;
                    return Ok(Some(end));
                }
            }
        }
        let mut row = Row { command: kept.first, count: kept.count, look, origin, clip, stretch: LoomStretch::default(), pictures: 0..0, alphas: 0..0, cuts: 0..0, sources: 0..0, row_len: 0, age: 0, is_still: false, is_packed: false, has_path: false, is_refused: true };
        if !commands.iter().all(repeats) || commands.iter().any(|c| matches!(c.step, Step::Group { end: until, .. } if until as usize > end)) {
            batch.kept.as_mut().unwrap().now.rows.push(row);
            return Ok(None);
        }
        let seen = std::mem::take(&mut batch.kept.as_mut().unwrap().now.seen);
        batch.next_row = usize::MAX;
        SEEN.set(Some(seen));
        let item_start = stage(|s| s.frame.items.len());
        let before = extras(batch);
        record(kept.count as usize >= MIN_ITEMS);
        let mut cut_items = Vec::new();
        let mut cut_positions = Vec::new();
        let result = if has_capture {
            let row_cuts = {
                let cap = batch.recording_row.as_mut().unwrap();
                cap.handled = true;
                cap.item_start = item_start;
                std::mem::take(&mut cap.row_cuts)
            };
            cut_items.reserve(row_cuts.len());
            cut_positions.reserve(row_cuts.len());
            let mut walked = Ok(());
            for pair in row_cuts.windows(2) {
                let items_now = stage(|s| s.frame.items.len());
                cut_positions.push((items_now, batch.wholes.len()));
                cut_items.push(((pair[0] - at) as u32, (items_now - item_start) as u32));
                walked = self.walk_steps(batch, pair[0]..pair[1], canvas);
                if walked.is_err() { break; }
            }
            if walked.is_ok() {
                let items_now = stage(|s| s.frame.items.len());
                cut_positions.push((items_now, batch.wholes.len()));
                cut_items.push(((end - at) as u32, (items_now - item_start) as u32));
            }
            walked
        } else {
            self.walk_steps(batch, at..end, canvas)
        };
        let mut stretch = loom_record_end();
        let mut seen = SEEN.take().unwrap_or_default();
        let is_alone = extras(batch) == before;
        batch.next_row = next;
        result?;
        let mut packed_slot = None;
        let row_len = stretch.end.saturating_sub(stretch.start);
        if is_alone && stretch.whole && seen.iter().all(|picture| picture[2] != 0) {
            let entries = batch.exit_alphas.entries();
            let alpha_from = entries.partition_point(|e| e.1 < item_start);
            let row_alphas = &entries[alpha_from..];
            let pack = batch.hosted_depth > 0 || self.scene.exits.sources.is_empty() || has_capture;
            let packed_alphas: Box<[(u32, f64)]> = if pack && !row_alphas.is_empty() {
                row_alphas.iter().filter_map(|&(alpha, at)| match alpha {
                    super::super::exit_groups::Alpha::Fill(value) => Some(((at - item_start) as u32, value)),
                    super::super::exit_groups::Alpha::Shadow(_) => None,
                }).collect()
            } else {
                Box::default()
            };
            let (retained, has_path) = stage(|s| {
                let retained = pack && packed_alphas.len() == row_alphas.len() && s.retain_row_with_alphas(&mut stretch, packed_alphas);
                let has_path = !retained && s.frame.items[stretch.start as usize..stretch.end as usize].iter().any(|item| matches!(item.shape, Shape::Path(..)));
                (retained, has_path)
            });
            let first_alpha = batch.kept.as_ref().unwrap().now.alphas.len();
            if retained {
                packed_slot = Some((stretch.start as usize, row_len));
                if !row_alphas.is_empty() {
                    batch.exit_alphas.truncate(item_start);
                }
            } else if !row_alphas.is_empty() {
                let stored: Vec<_> = row_alphas.iter().map(|&(alpha, at)| ((at - item_start) as u32, alpha)).collect();
                batch.kept.as_mut().unwrap().now.alphas.extend(stored);
            }
            let (first_cut, first_source, saved_source_count) = {
                let nested: &[RowSource] = if has_capture {
                    &batch.recording_row.as_ref().unwrap().nested
                } else {
                    &[]
                };
                let now = &mut batch.kept.as_mut().unwrap().now;
                let first_cut = now.cuts.len();
                now.cuts.extend_from_slice(&cut_items);
                let first_source = now.sources.len();
                for source in nested {
                    if !now.sources[first_source..].iter().any(|k| k.start == source.start && k.end == source.end) {
                        now.sources.push(RowSource { wholes: 0..0, ..source.clone() });
                    }
                }
                (first_cut, first_source, now.sources.len() - first_source)
            };
            let walk = batch.kept.as_mut().unwrap();
            walk.now.pictures.append(&mut seen);
            row = Row {
                stretch,
                pictures: first..walk.now.pictures.len(),
                alphas: first_alpha..walk.now.alphas.len(),
                cuts: first_cut..first_cut + cut_items.len(),
                sources: first_source..first_source + saved_source_count,
                row_len,
                is_still: stretch.cut,
                is_packed: retained,
                has_path,
                is_refused: false,
                ..row
            };
        }
        if has_capture {
            let cap = batch.recording_row.as_mut().unwrap();
            cap.handled = true;
            cap.packed = packed_slot;
            cap.cut_items = cut_items;
            cap.cut_positions = cut_positions;
        }
        let walk = batch.kept.as_mut().unwrap();
        walk.now.rows.push(row);
        seen.clear();
        walk.now.seen = seen;
        Ok(Some(end))
    }
}

