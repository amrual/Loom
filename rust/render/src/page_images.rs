#[path = "scrubber.rs"]
mod scrubber;
use crate::{
    geometry::{Affine, Edges},
    list::{DisplayList, Error, MAX_COMMANDS, Picture, Revision},
    page_paint::{First, ImageRequest, PagePaint, visible_ops},
    placement::ImageDrawing,
    runtime::{DisplayLayer, Op, Size, layer_pose, transform},
};
use loom_runtime::{
    display::{KeptCommands, KeptRange},
    page::Snapshot,
};

#[derive(Clone)]
pub struct ImageAsset {
    pub handle: u32,
    pub size: Size,
    pub tint: Option<u32>,
    pub time: f64,
    pub grows: f32,
    pub viewport: Option<Affine>,
}

impl ImageAsset {
    pub fn particle_size(&self, layout: Option<&crate::runtime::PageLayout>, element: u32, side: f64) -> Size {
        if layout.is_some_and(|p| p.sprite_particles(element)) {
            Size { width: side, height: side }
        } else {
            self.size
        }
    }
}

#[derive(Default)]
pub struct ParticleTurns {
    pictures: std::collections::HashSet<(u32, Option<u32>, u64)>,
    pixels: f64,
}

impl ParticleTurns {
    pub fn allows(&mut self, resources: &dyn crate::runtime::Bindings, child: &loom_runtime::display::Command, magnitude: f64, backing: f64) -> bool {
        let loom_runtime::display::Step::Spark { art: Some(art), scale, tint, .. } = child.step else { return true };
        if resources.layout().is_some_and(|p| p.sprite_particles(child.element)) {
            return true;
        }
        let Some(image) = resources.particle_art(art) else { return false };
        let detail = magnitude * scale.max(1. / 16.).log2().ceil().exp2();
        let key = (image.handle, tint.map(|[r, g, b, _]| crate::runtime::packed([r, g, b, 1.], 1.)).or(image.tint), detail.to_bits());
        if self.pictures.contains(&key) {
            return true;
        }
        let total = self.pixels + image.size.width * image.size.height * (detail * backing).powi(2);
        if !(0.0..=1_048_576.).contains(&total) {
            return false;
        }
        self.pictures.insert(key);
        self.pixels = total;
        true
    }
}

/// The picture that an app replaces with a fade, and how far the new one has come.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LeavingPicture {
    pub handle: u32,
    pub size: Size,
    pub progress: f32,
    pub rate: f32,
}

pub const THEME_WALLPAPER: &str = "\u{1f}wallpaper";

fn named<'a>(snapshot: &Snapshot<'_, '_>, name: &'a str) -> ImageRequest<'a> {
    let color = |token| crate::runtime::packed(snapshot.layout.theme.token(token), 1.);
    ImageRequest {
        identity: Default::default(),
        name: name.into(),
        shape: Default::default(),
        placement: crate::placement::Placement::Fit,
        sampling: Default::default(),
        mode: "fit".into(),
        tint_rgba: None,
        current_rgba: color("text"),
        accent_rgba: color("accent"),
        tint: loom_runtime::model::Value::Null,
        symbol: loom_runtime::model::Value::Null,
        grayscale: false,
        inline_emoji: false,
        original_colors: false,
        asked: None,
        optional: false,
        bitmap: false,
        placeholder_gradient: None,
        first: None,
    }
}

#[derive(Clone, Copy)]
struct PlainPicture {
    command: u32,
    hold: u32,
    offset: [f64; 2],
    picture: Picture,
    placement: crate::placement::Placement,
    sampling: crate::sampling::Sampling,
    size: Size,
}

#[derive(Default)]
pub struct PageImages {
    revision: Option<(Revision, Affine)>,
    stale: bool,
    plain: Vec<PlainPicture>,
    fresh: Vec<u32>,
    keeps: bool,
    last_plain: Vec<PlainPicture>,
    session: Option<u64>,
    has_segments: bool,
    instances: Vec<(u32, Option<usize>)>,
    drawings: Vec<ImageDrawing>,
    inline: Option<Vec<ImageRequest<'static>>>,
    assets: Vec<Option<ImageAsset>>,
    pub(crate) masks: std::collections::BTreeMap<u32, ImageAsset>,
    pub(crate) arts: Vec<Option<ImageAsset>>,
    pub(crate) patterns: Vec<Option<ImageAsset>>,
    pub(crate) row_icons: std::collections::BTreeMap<u32, ImageAsset>,
    pub(crate) segment_icons: std::collections::BTreeMap<(u32, usize), ImageAsset>,
    pub(crate) uncut: std::collections::BTreeSet<u32>,
    pub grouped: Vec<u32>,
}

pub enum ImageTransition {
    Page,
    Immediate,
    Hosted(String, f32),
}

impl PageImages {
    pub fn forget(&mut self) {
        self.stale = true;
    }

    pub fn is_stale(&self) -> bool {
        self.stale
    }

    pub(crate) fn keeps(&self, commands: &std::ops::Range<u32>) -> bool {
        self.keeps && self.fresh.get(self.fresh.partition_point(|&at| at < commands.start)).is_none_or(|&at| at >= commands.end)
    }

    pub fn resolve_inline(
        requests: Vec<ImageRequest<'static>>,
        prepare: impl FnOnce(&mut Self) -> Result<(), Error>,
    ) -> Result<Vec<Option<ImageAsset>>, Error> {
        let mut batch = Self {
            inline: Some(requests),
            ..Default::default()
        };
        prepare(&mut batch)?;
        Ok(batch.assets)
    }

    pub fn answer_inline(
        &mut self,
        mut resolve: impl FnMut(&mut ImageRequest<'_>) -> Result<Option<ImageAsset>, Error>,
    ) -> Result<bool, Error> {
        let Some(requests) = &mut self.inline else {
            return Ok(false);
        };
        if requests.len() > MAX_COMMANDS {
            return Err(Error::Limit);
        }
        self.assets.clear();
        for request in requests {
            self.assets.push(resolve(request)?);
        }
        Ok(true)
    }

    pub fn prepare(
        &mut self,
        snapshot: &Snapshot<'_, '_>,
        parent: Affine,
        mut resolve: impl FnMut(&ImageRequest<'_>) -> Result<Option<ImageAsset>, Error>,
    ) -> Result<bool, Error> {
        self.prepare_placed(snapshot, parent, |request, _| resolve(request))
    }

    pub fn prepare_placed(
        &mut self,
        snapshot: &Snapshot<'_, '_>,
        parent: Affine,
        mut resolve: impl FnMut(&mut ImageRequest<'_>, Option<u32>) -> Result<Option<ImageAsset>, Error>,
    ) -> Result<bool, Error> {
        self.prepare_kept(snapshot, parent, &[], &mut (), |_, _| None, |_, _| None, |_, _, _| ImageTransition::Page, |_, request, instance| {
            Ok(resolve(request, instance)?.map(|asset| (asset, None)))
        })
    }

    pub fn prepare_kept<C>(
        &mut self,
        snapshot: &Snapshot<'_, '_>,
        parent: Affine,
        kept: &[KeptRange],
        source: &mut C,
        mut keep: impl FnMut(&mut C, u32) -> Option<u32>,
        leaving: impl Fn(&C, u32) -> Option<LeavingPicture>,
        mut transition: impl FnMut(&mut C, &ImageRequest<'_>, u32) -> ImageTransition,
        mut resolve: impl FnMut(&mut C, &mut ImageRequest<'_>, Option<u32>) -> Result<Option<(ImageAsset, Option<u32>)>, Error>,
    ) -> Result<bool, Error> {
        self.keeps = false;
        if self.answer_inline(|request| Ok(resolve(source, request, None)?.map(|(asset, _)| asset)))? {
            return Ok(true);
        }
        let stamp = (Revision::from(snapshot), parent);
        if !self.stale && self.revision == Some(stamp) {
            return Ok(false);
        }
        let kept = if self.revision.is_some_and(|(_, last)| last == parent) { kept } else { &[] };
        self.keeps = !kept.is_empty();
        self.fresh.clear();
        let mut kept = KeptCommands::new(kept);
        std::mem::swap(&mut self.plain, &mut self.last_plain);
        self.plain.clear();
        self.revision = None;
        self.stale = false;
        if !parent.is_finite() {
            return Err(Error::Geometry);
        }
        self.instances.clear();
        let page = PagePaint::new(snapshot.session);
        let mut total = 0;
        let mut used = 0;
        self.segment_icons.clear();
        self.masks.clear();
        self.arts.clear();
        self.patterns.clear();
        self.row_icons.clear();
        self.uncut.clear();
        if self.session != Some(snapshot.session_id) {
            self.session = Some(snapshot.session_id);
            self.has_segments = snapshot
                .session
                .document()
                .tree
                .nodes
                .iter()
                .any(|node| {
                    node.kind == crate::Kind::Segments as u8 || node.kind == crate::Kind::StepSlider as u8
                });
        }
        let drawing = snapshot.display.drawing();
        if let Some(scene) = drawing {
            total += scene.arts.len();
            if total > MAX_COMMANDS {
                return Err(Error::Limit);
            }
            for name in &scene.arts {
                self.arts.push(resolve(source, &mut named(snapshot, name), None)?.map(|(asset, _)| asset));
            }
            let need_patterns = !scene.patterns.is_empty();
            let need_row_labels = !scene.row_labels.is_empty();
            let need_masks_or_segments = !scene.masks.is_empty() || self.has_segments;
            if need_patterns {
                self.patterns.resize_with(scene.patterns.len(), || None);
            }
            if need_row_labels {
                total += scene.row_labels.len();
                if total > MAX_COMMANDS {
                    return Err(Error::Limit);
                }
            }
            if need_patterns || need_row_labels || need_masks_or_segments {
                for command in &scene.commands {
                    use loom_runtime::display::{Effect, MaskOperand, Step};
                    match command.step {
                        Step::Pattern { pattern: index, frame, .. } if need_patterns => {
                            total += 1;
                            if total > MAX_COMMANDS {
                                return Err(Error::Limit);
                            }
                            let pattern = scene.patterns.get(index as usize).ok_or(Error::Index)?;
                            let mut request = ImageRequest {
                                mode: "fill".into(),
                                current_rgba: 0x000000ff,
                                original_colors: true,
                                asked: Some(pattern.size.unwrap_or([frame.width, frame.height])),
                                optional: true,
                                bitmap: pattern.blends,
                                ..named(snapshot, pattern.name.as_deref().unwrap_or(THEME_WALLPAPER))
                            };
                            self.patterns[index as usize] = resolve(source, &mut request, None)?.map(|(asset, _)| asset);
                        }
                        Step::RowLabel { label, frame } if need_row_labels => {
                            let row = scene.row_labels.get(label as usize).ok_or(Error::Index)?;
                            if row.size.is_some() || row.text.is_empty() {
                                continue;
                            }
                            let mut request = ImageRequest {
                                shape: crate::list::BoxShape { frame, ..Default::default() },
                                current_rgba: crate::runtime::packed(row.color, 1.),
                                original_colors: true,
                                ..named(snapshot, &row.text)
                            };
                            if let Some((asset, _)) = resolve(source, &mut request, None)? {
                                self.row_icons.insert(label, asset);
                            }
                        }
                        Step::Group { effect: Effect::Mask { bounds, operand, .. }, .. } if need_masks_or_segments => {
                            let MaskOperand::Image { name, slice, .. } = scene.masks.get(operand as usize).ok_or(Error::Index)? else {
                                continue;
                            };
                            if name.is_empty() || bounds.width <= 0. || bounds.height <= 0. {
                                continue;
                            }
                            total += 1;
                            if total > MAX_COMMANDS {
                                return Err(Error::Limit);
                            }
                            let mode = slice.as_deref().unwrap_or("fit");
                            let mut request = ImageRequest {
                                identity: Default::default(),
                                name: name.as_ref().into(),
                                shape: crate::list::BoxShape { frame: bounds, ..Default::default() },
                                placement: crate::placement::Placement::parse(mode).unwrap_or_default(),
                                sampling: Default::default(),
                                mode: "\x1fmask".into(),
                                tint_rgba: Some(0xffffffff),
                                current_rgba: 0xffffffff,
                                accent_rgba: crate::runtime::packed(snapshot.layout.theme.token("accent"), 1.),
                                tint: loom_runtime::model::Value::Null,
                                symbol: loom_runtime::model::Value::Null,
                                grayscale: false,
                                inline_emoji: false,
                                original_colors: true,
                                asked: None,
                                optional: false,
                                bitmap: false,
                                placeholder_gradient: None,
                                first: None,
                            };
                            if let Some((asset, _)) = resolve(source, &mut request, None)? {
                                self.masks.insert(operand, asset);
                            }
                        }
                        Step::Control { kind: crate::Kind::StepSlider, frame } if need_masks_or_segments => {
                            let (element, instance) = (command.element, command.instance);
                            let layer = DisplayLayer { element, instance, frame, clip: frame, opacity: 1., ops: 0 };
                            for (index, name) in crate::step_fills::StepFills::pictures(snapshot, instance)? {
                                total += 1;
                                if total > MAX_COMMANDS {
                                    return Err(Error::Limit);
                                }
                                let Some(mut request) = scrubber::icon(snapshot, &layer, &name) else { continue };
                                request.optional = true;
                                if let Some((asset, _)) = resolve(source, &mut request, Some(instance))? {
                                    self.segment_icons.insert((element, index), asset);
                                }
                            }
                        }
                        Step::Control { kind: crate::Kind::Segments, .. } if need_masks_or_segments => {
                            let Some((titles, _)) = snapshot.layout.segment_titles(command.element) else {
                                continue;
                            };
                            let color = |token| crate::runtime::packed(snapshot.layout.theme.token(token), 1.);
                            let icons = scene.segment_icons(snapshot.layout, command.element);
                            for (index, icon) in icons.iter().enumerate() {
                                total += 1;
                                if total > MAX_COMMANDS {
                                    return Err(Error::Limit);
                                }
                                let mut request = ImageRequest {
                                    identity: Default::default(),
                                    name: icon.name.as_str().into(),
                                    shape: crate::list::BoxShape {
                                        frame: crate::Frame {
                                            width: 18.,
                                            height: 18.,
                                            ..Default::default()
                                        },
                                        ..Default::default()
                                    },
                                    placement: crate::placement::Placement::Fit,
                                    sampling: Default::default(),
                                    mode: "fit".into(),
                                    tint_rgba: None,
                                    current_rgba: color(if titles.white { "white" } else { "text" }),
                                    accent_rgba: color("accent"),
                                    tint: loom_runtime::model::Value::Null,
                                    symbol: loom_runtime::model::Value::Null,
                                    grayscale: false,
                                    inline_emoji: false,
                                    original_colors: false,
                                    asked: None,
                                    optional: false,
                                    bitmap: false,
                                    placeholder_gradient: None,
                                    first: None,
                                };
                                if let Some((asset, _)) = resolve(source, &mut request, None)? {
                                    self.segment_icons.insert((command.element, index), asset);
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
        let default_colors = (
            crate::runtime::packed(snapshot.layout.theme.token("accent"), 1.),
            crate::runtime::packed(snapshot.layout.theme.token("text"), 1.),
        );
        let has_sprites = drawing.is_some_and(|scene| !scene.sprite_images.is_empty());
        let has_maps = drawing.is_some_and(|scene| !scene.map_images.is_empty());
        let mut rolling_rows: Option<Vec<std::ops::Range<u32>>> = None;
        let mut rolling_cursor = 0usize;
        visible_ops(snapshot.display, |command, layer, op| {
            if !matches!(op, Op::Picture { .. }) {
                return Ok(());
            }
            let before = kept.before(command);
            let clip = if command == u32::MAX && parent == Affine::IDENTITY {
                crate::Frame { width: snapshot.viewport.width, height: snapshot.viewport.height, ..Default::default() }
            } else { layer.clip };
            if clip != layer.frame
                && !Edges::frame(clip).intersect(Edges::frame(layer.frame)).positive()
                && !drawing.is_some_and(|scene| {
                    if !scene.is_rolling() {
                        return false;
                    }
                    let rows = rolling_rows.get_or_insert_with(|| {
                        let mut ranges: Vec<std::ops::Range<u32>> = scene.recordable_rows().collect();
                        if ranges.len() > 1 {
                            ranges.sort_unstable_by_key(|r| (r.start, r.end));
                            let mut write = 0;
                            for i in 1..ranges.len() {
                                if ranges[i].start <= ranges[write].end {
                                    ranges[write].end = ranges[write].end.max(ranges[i].end);
                                } else {
                                    write += 1;
                                    ranges[write] = ranges[i].clone();
                                }
                            }
                            ranges.truncate(write + 1);
                        }
                        ranges
                    });
                    while rolling_cursor < rows.len() && rows[rolling_cursor].end <= command {
                        rolling_cursor += 1;
                    }
                    rows.get(rolling_cursor).is_some_and(|row| row.start <= command)
                })
                && layer_pose(snapshot.layout, layer) == Default::default()
            {
                if before.is_some() { self.fresh.push(command); }
                self.instances.push((layer.instance, None));
                return Ok(());
            }
            if let Some(before) = before
                && let Ok(at) = self.last_plain.binary_search_by_key(&before, |plain| plain.command)
                && snapshot.layout.image_fade(layer.element).is_none()
                && let Some(hold) = keep(source, self.last_plain[at].hold)
            {
                let mut plain = PlainPicture { command, hold, ..self.last_plain[at] };
                (plain.picture.shape.frame.x, plain.picture.shape.frame.y) = (layer.frame.x + plain.offset[0], layer.frame.y + plain.offset[1]);
                plain.picture.image = plain.picture.shape.frame;
                if used == self.drawings.len() {
                    self.drawings.push(ImageDrawing::default());
                }
                let place = transform(layer.frame, layer_pose(snapshot.layout, layer))?.then(parent);
                let drawing = &mut self.drawings[used];
                drawing.prepare(plain.picture, plain.placement, plain.size, place, snapshot.layout.layout.scale, None)?;
                drawing.sample(plain.sampling, plain.placement);
                if plain.picture.shape.radii != [0.; 4] && !plain.placement.clips() {
                    self.uncut.insert(layer.instance);
                }
                total += drawing.list().commands.len();
                if total > MAX_COMMANDS {
                    return Err(Error::Limit);
                }
                self.plain.push(plain);
                self.instances.push((layer.instance, Some(used)));
                used += 1;
                return Ok(());
            }
            if before.is_some() {
                self.fresh.push(command);
            }
            if has_sprites && let Some((name, part)) = drawing.and_then(|scene| scene.sprite_images.get(&layer.element)) {
                let mut request = named(snapshot, name);
                request.shape.frame = layer.frame;
                request.original_colors = true;
                let Some((asset, _)) = resolve(source, &mut request, Some(layer.instance))? else {
                    self.instances.push((layer.instance, None));
                    return Ok(());
                };
                if used == self.drawings.len() { self.drawings.push(ImageDrawing::default()); }
                let drawing = &mut self.drawings[used];
                drawing.prepare_region(asset.handle, asset.size, *part, layer.frame)?;
                total += drawing.list().commands.len();
                if total > MAX_COMMANDS { return Err(Error::Limit); }
                self.instances.push((layer.instance, Some(used)));
                used += 1;
                return Ok(());
            }
            if has_maps && let Some(map) = drawing.and_then(|scene| scene.map_images.get(&layer.element)) {
                let mut images = Vec::with_capacity(map.names.len());
                for name in &map.names {
                    if name.is_empty() {
                        images.push(None);
                        continue;
                    }
                    let mut request = named(snapshot, name);
                    request.shape.frame = layer.frame;
                    request.original_colors = true;
                    images.push(resolve(source, &mut request, Some(layer.instance))?.map(|(asset, _)| (asset.handle, asset.size)));
                }
                if used == self.drawings.len() { self.drawings.push(ImageDrawing::default()); }
                let drawing = &mut self.drawings[used];
                drawing.prepare_tiles(&map.tiles, &images)?;
                total += drawing.list().commands.len();
                if total > MAX_COMMANDS { return Err(Error::Limit); }
                self.instances.push((layer.instance, Some(used)));
                used += 1;
                return Ok(());
            }
            let icons = snapshot.display.drawing().map_or(&[][..], |scene| scene.control_icons(layer.element));
            if !icons.is_empty() {
                let place = transform(layer.frame, layer_pose(snapshot.layout, layer))?.then(parent);
                if used == self.drawings.len() {
                    self.drawings.push(ImageDrawing::default());
                }
                let drawing = &mut self.drawings[used];
                drawing.clear();
                for icon in icons {
                    let Some(mut request) = scrubber::icon(snapshot, layer, &icon.name) else { continue };
                    let Some((asset, _)) = resolve(source, &mut request, Some(layer.instance))? else { continue };
                    request.shape.frame = icon.frame(asset.size);
                    drawing.append(
                        Picture {
                            handle: asset.handle,
                            time: asset.time,
                            shape: request.shape,
                            image: request.shape.frame,
                            tint: asset.tint,
                            opacity: icon.opacity as f32,
                            grows: asset.grows,
                        },
                        request.placement,
                        asset.size,
                        place,
                        snapshot.layout.layout.scale,
                        asset.viewport,
                    )?;
                }
                total += drawing.list().commands.len();
                if total > MAX_COMMANDS {
                    return Err(Error::Limit);
                }
                self.instances.push((layer.instance, Some(used)));
                used += 1;
                return Ok(());
            }
            let scrubber = scrubber::request(snapshot, layer);
            let is_scrubber = scrubber.is_some();
            let (mut request, mark) = match scrubber {
                Some(request) => (request, None),
                None => page.image_with_checkmark(snapshot.layout, layer, op, default_colors)?,
            };
            let frame = request.shape.frame;
            if !is_scrubber && (frame.width <= 0. || frame.height <= 0.) {
                self.instances.push((layer.instance, None));
                return Ok(());
            }
            if request.shape.radii != [0.; 4] && !request.placement.clips() {
                self.uncut.insert(layer.instance);
            }
            let swap = transition(source, &request, layer.element);
            let fade = match &swap {
                ImageTransition::Page => snapshot.layout.image_fade(layer.element),
                ImageTransition::Immediate => None,
                ImageTransition::Hosted(old, progress) => Some((old.as_str(), None, *progress)),
            };
            if let Some((old, tint, progress)) = fade {
                let place = transform(layer.frame, layer_pose(snapshot.layout, layer))?.then(parent);
                if used == self.drawings.len() {
                    self.drawings.push(ImageDrawing::default());
                }
                let drawing = &mut self.drawings[used];
                drawing.crossfade((progress, 0.), |drawing, leaving| {
                    let mut face = page.image(snapshot.layout, layer, op)?;
                    if leaving {
                        face.name = old.into();
                        face.first = face.first.map(|_| First::Leaving);
                        face.tint_rgba = tint.map(|ink| crate::runtime::packed(ink, 1.));
                    }
                    if let Some((asset, _)) = resolve(source, &mut face, Some(layer.instance))? {
                        drawing.append(
                            Picture {
                                handle: asset.handle,
                                time: asset.time,
                                shape: face.shape,
                                image: face.shape.frame,
                                tint: asset.tint,
                                opacity: 1.,
                                grows: asset.grows,
                            },
                            face.placement,
                            asset.size,
                            place,
                            snapshot.layout.layout.scale,
                            asset.viewport,
                        )?;
                        drawing.sample(face.sampling, face.placement);
                    }
                    Ok(())
                })?;
                total += drawing.list().commands.len();
                if total > MAX_COMMANDS {
                    return Err(Error::Limit);
                }
                self.instances.push((layer.instance, Some(used)));
                used += 1;
                return Ok(());
            }
            let mark = if is_scrubber { page.checkmark(layer)? } else { mark };
            let overlay = mark.and_then(|(name, selected, _)| {
                let [opacity, scale] = snapshot.display.drawing()
                    .and_then(|scene| scene.checkmark_pose(request.identity))
                    .unwrap_or([if selected { 1. } else { 0. }, 1.]);
                (opacity > 0.).then_some((name, opacity, scale))
            });
            if overlay.is_some() && matches!(request.symbol, loom_runtime::model::Value::Null) {
                request.asked.get_or_insert([0.; 2]);
            }
            if let Some((asset, hold)) = resolve(source, &mut request, Some(layer.instance))? {
                let slot = used;
                used += 1;
                if slot == self.drawings.len() {
                    self.drawings.push(ImageDrawing::default());
                }
                let scrubbed = snapshot.display.drawing().and_then(|s| s.scrubber_frame(layer.element, asset.size));
                if let Some(rect) = scrubbed {
                    request.shape.frame = rect;
                }
                if request.shape.frame.width <= 0. || request.shape.frame.height <= 0. {
                    self.instances.push((layer.instance, None));
                    return Ok(());
                }
                let place =
                    transform(layer.frame, layer_pose(snapshot.layout, layer))?.then(parent);
                let drawing = &mut self.drawings[slot];
                if let Some((_, _, clipped)) = mark {
                    drawing.center_checkmark(&mut request, &asset, clipped);
                }
                let picture = Picture {
                    handle: asset.handle,
                    time: asset.time,
                    shape: request.shape,
                    image: request.shape.frame,
                    tint: asset.tint,
                    opacity: 1.,
                    grows: asset.grows,
                };
                if let Some(hold) = hold
                    && request.placeholder_gradient.is_none()
                    && !is_scrubber && scrubbed.is_none() && mark.is_none() && asset.viewport.is_none() && command != u32::MAX
                {
                    let offset = [picture.shape.frame.x - layer.frame.x, picture.shape.frame.y - layer.frame.y];
                    self.plain.push(PlainPicture { command, hold, offset, picture, placement: request.placement, sampling: request.sampling, size: asset.size });
                }
                if let Some(colors) = request.placeholder_gradient {
                    drawing.prepare_gradient(request.shape, colors)?;
                } else {
                    let scale = snapshot.layout.layout.scale;
                    match leaving(source, asset.handle) {
                        Some(old) => drawing.crossfade((old.progress, old.rate), |drawing, leaves| {
                            let (handle, size) = if leaves { (old.handle, old.size) } else { (asset.handle, asset.size) };
                            drawing.append(Picture { handle, ..picture }, request.placement, size, place, scale, asset.viewport)
                        })?,
                        None => drawing.prepare(picture, request.placement, asset.size, place, scale, asset.viewport)?,
                    }
                    drawing.sample(request.sampling, request.placement);
                }
                if let Some((name, opacity, scale)) = overlay {
                    request.name = name.into();
                    request.first = request.first.map(|_| First::Leaving);
                    request.shape = crate::list::BoxShape { frame, ..Default::default() };
                    if let Some((overlay, _)) = resolve(source, &mut request, Some(layer.instance))? {
                        drawing.push_checkmark(request, overlay, opacity, scale)?;
                    }
                }
                total += drawing.list().commands.len();
                if total > MAX_COMMANDS {
                    return Err(Error::Limit);
                }
                self.instances.push((layer.instance, Some(slot)));
            } else {
                self.instances.push((layer.instance, None));
            }
            Ok(())
        })?;
        self.drawings.truncate(used);
        self.instances.sort_unstable_by_key(|i| i.0);
        if self.instances.windows(2).any(|p| p[0].0 == p[1].0) {
            return Err(Error::Index);
        }
        self.revision = Some(stamp);
        Ok(true)
    }

    pub fn placed_pictures(&self) -> impl Iterator<Item = &[Picture]> {
        self.drawings.iter().map(|drawing| drawing.list().pictures)
    }

    pub fn set_picture_time(&mut self, slot: usize, handle: u32, time: f64) -> bool {
        self.drawings
            .get_mut(slot)
            .is_some_and(|drawing| drawing.set_time(handle, time))
    }

    pub fn drawing(
        &self,
        layer: &DisplayLayer,
        expected: Revision,
    ) -> Result<DisplayList<'_>, Error> {
        if self.revision.map(|stamp| stamp.0) != Some(expected) {
            return Err(Error::Resource);
        }
        let index = self
            .instances
            .binary_search_by_key(&layer.instance, |i| i.0)
            .map_err(|_| Error::Resource)?;
        Ok(self.instances[index]
            .1
            .map_or_else(DisplayList::default, |slot| self.drawings[slot].list()))
    }
}
