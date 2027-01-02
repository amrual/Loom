use super::super::super::swap;
use crate::desktop::{media::runtime_samples::{copy, dimensions}, shader_fill};
use super::super::{Batch, DisplayList, Stage, runtime_batch, soft::panel};
use super::{Error, NativePage, PageResources, Prepared, TextureHosts, resources::{DecodedPicture, Face, NamedPictures, ShapedText}};
use crate::desktop::media::{loom_image_stamp, named_pictures::{HostPicture, StandIns, registered_image_epoch}};
use loom_render::{
    Kind,
    bindings::SceneEffect,
    drawing::Step,
    glyph_atlas::{self, Measurement, Plan},
    list::TextLine,
    runtime::{Display, Grid, packed},
    scene_pictures::{
        FillPicture, GlyphAtlas, NamedTexture, PanelImage, PanelTexture, ShaderGlyphAtlas,
        ShownTexture, letter,
    },
};
use loom_render::{page_font::PageFont, runtime::Snapshot, scene_pictures::ScenePictures};
use safer_ffi::prelude::*;
use std::sync::Arc;

pub(super) type ModelSource = extern "C" fn(char_p::Raw, u64);
thread_local! { pub(super) static MODEL_SOURCE: std::cell::Cell<Option<ModelSource>> = const { std::cell::Cell::new(None) }; }

pub type OwnModels = Vec<(String, Arc<[u8]>)>;
thread_local! { static OWN_MODELS: std::cell::RefCell<OwnModels> = const { std::cell::RefCell::new(Vec::new()) }; }

pub fn set_own_models(models: OwnModels) {
    OWN_MODELS.set(models);
}

const MOST_EFFECT_WORK: f32 = 2e7;
const MOST_TEXTURE_BYTES: usize = 32 << 20;
const MOST_NESTED_TEXTURES: usize = 4;

struct Program {
    id: u32,
    words: Vec<u32>,
}

impl Drop for Program {
    fn drop(&mut self) {
        shader_fill::loom_program_close(self.id);
    }
}

struct HeldTexture {
    source: u64,
    is_reduced: bool,
    display: Display,
    page: NativePage,
    panel: panel::KeptPanel,
    picture: Option<FillPicture>,
    turn: u64,
    changed: Option<u64>,
}

struct HeldAsset {
    name: String,
    is_reduced: bool,
    image: (u32, u32),
    picture: Option<FillPicture>,
    turn: u64,
}

#[derive(Default)]
struct HeldSprites {
    images: Vec<(String, (u32, u32))>,
    epoch: u64,
}

impl HeldSprites {
    fn stamped(image: HostPicture) -> (u32, u32) {
        if image.ticket == 0 { (image.id, loom_image_stamp(image.id)) } else { (0, 0) }
    }

    fn changed(&self) -> bool {
        !self.images.is_empty() && self.epoch != registered_image_epoch()
            || self.images.iter().any(|(_, image)| loom_image_stamp(image.0) != image.1)
    }

    fn refresh(&mut self, pictures: &mut NamedPictures, frames: &mut ScenePictures) -> bool {
        let epoch = registered_image_epoch();
        let mut awaits = false;
        if self.changed() {
            self.images.retain(|(name, held)| {
                if !frames.holds_sprite(name) { return false; }
                let image = pictures.sprite_image(name);
                if image.awaits_sprite() {
                    awaits = true;
                    return true;
                }
                let is_same = image.ticket == 0 && *held == Self::stamped(image);
                if !is_same { frames.forget_sprite(name); }
                is_same
            });
        }
        if !awaits { self.epoch = epoch; }
        awaits
    }

    fn hold(&mut self, name: &str, image: HostPicture) {
        self.images.retain(|(held, _)| held != name);
        self.images.push((name.to_owned(), Self::stamped(image)));
    }
}

#[derive(Default)]
struct ElementTextures {
    held: Vec<HeldTexture>,
    turn: u64,
    depth: usize,
}

#[derive(Default)]
pub(super) struct DesktopScenes {
    elements: ElementTextures,
    assets: Vec<HeldAsset>,
    sprites: HeldSprites,
    programs: Vec<Program>,
    pub(super) frames: ScenePictures,
    pub(super) owner: u64,
    files: loom_render::scene_files::Files<loom_bridge::scene_files::Ticket>,
    textures: Vec<(DecodedPicture, Arc<[u8]>)>,
    shader_blocks: Vec<ShapedText>,
    uploaded: bool,
    refined: bool,
    generation: u64,
}

impl NativePage {
    pub fn proof_with_model(name: &str, data: &[u8]) -> Result<Self, String> {
        use loom_render::scene_pictures::{ModelLibrary, Trust};
        let model = ModelLibrary::default().asset(name, None, Some(data), Trust::App)
            .map_err(|error| format!("model {name}: {error:?}"))?;
        let mut page = Self { empty_secret_host: true, ..Self::default() };
        page.scenes.frames.models.push((name.to_owned(), model));
        Ok(page)
    }
}

impl DesktopScenes {
    pub fn restarted(&mut self) -> Self {
        let mut scenes = Self::default();
        scenes.elements.depth = self.elements.depth;
        scenes.frames.models = std::mem::take(&mut self.frames.models);
        scenes.owner = self.owner;
        scenes.files = std::mem::take(&mut self.files);
        scenes
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub(super) fn parts(&self, snapshot: &Snapshot<'_, '_>, mut add: impl FnMut(usize, u32, f64)) {
        for (index, (texture, _)) in self.textures.iter().enumerate() {
            if let Some(delay) = self.frames.independent(snapshot, index) && let Ok(id) = texture.handle() {
                add(index, id, delay);
            }
        }
    }

    pub(super) fn step(&mut self, snapshot: &Snapshot<'_, '_>, index: usize, now: f64) -> Option<(u32, f64)> {
        let wait = self.frames.step(snapshot, index, now)?;
        let image = self.frames.images().get(index)?;
        let (texture, shown) = self.textures.get_mut(index)?;
        if !Arc::ptr_eq(shown, &image.pixels) {
            texture.replace(image.width as u32, image.height as u32, &image.pixels).ok()?;
            *shown = image.pixels.clone();
            self.generation = self.generation.wrapping_add(1);
        }
        Some((texture.handle().ok()?, wait))
    }

    pub fn refining(&self) -> bool {
        self.frames.refining()
    }

    pub fn awaits(&self) -> bool {
        self.frames.awaits()
    }

    pub fn assets_changed(&self) -> bool {
        self.sprites.changed() || self.textures_changed()
    }

    fn textures_changed(&self) -> bool {
        self.files.has_arrived()
            || self.files.is_due(std::time::Instant::now())
            || self.assets.iter().any(|asset| loom_image_stamp(asset.image.0) != asset.image.1)
    }

    pub(super) fn request_models(&mut self, snapshot: &Snapshot<'_, '_>) {
        let owner = self.owner;
        self.files.prepare(std::time::Instant::now(), snapshot, &mut self.frames, false, || true, |name, _, file| {
            let own = OWN_MODELS.with_borrow(|own| Some(own.iter().find(|(own, _)| own == name)?.1.clone()));
            if let Some(data) = own {
                let ticket = loom_bridge::scene_files::Ticket::new(owner, file);
                loom_bridge::scene_files::deliver(ticket.id(), 0, 0, &data);
                return Some(ticket);
            }
            let source = MODEL_SOURCE.get()?;
            let name = char_p::Box::try_from(name.to_owned()).ok()?;
            let ticket = loom_bridge::scene_files::Ticket::new(owner, file);
            source(name.as_ref().into(), ticket.id());
            Some(ticket)
        });
    }

    pub(super) fn invalidate_textures(&mut self) {
        if !self.elements.held.is_empty() { self.frames.await_sprite(); }
    }

    pub(super) fn prepare_hosted(
        &mut self,
        snapshot: &Snapshot<'_, '_>,
        pictures: &mut NamedPictures,
        resources: &mut PageResources,
        hosts: TextureHosts<'_>,
    ) -> Result<(), Error> {
        self.prepare(false, snapshot, pictures, &mut resources.scene_pictures, &mut resources.shader_text, &mut resources.effects, &mut None, hosts)
    }

    pub fn prepare(
        &mut self,
        capture: bool,
        snapshot: &Snapshot<'_, '_>,
        pictures: &mut NamedPictures,
        handles: &mut Vec<(u32, u32)>,
        shader_text: &mut Vec<(u32, Vec<TextLine>)>,
        effects: &mut Vec<SceneEffect>,
        missing: &mut Option<String>,
        hosts: TextureHosts<'_>,
    ) -> Result<(), Error> {
        let scale = snapshot.display.surface().ok_or(Error::Surface)?.1.density();
        #[cfg(feature = "capture")]
        { self.frames.draw_seconds = crate::desktop::window::SCENE_DRAW_SECONDS.get(); }
        if hosts.changed { self.invalidate_textures(); }
        if self.textures_changed() { self.frames.await_sprite(); }
        let mut awaiting = self.sprites.refresh(pictures, &mut self.frames);
        self.frames.glyph_mask = Some(glyph_mask);
        self.frames.glyph_atlas = Some(glyph_atlas);
        self.frames.direct_glyph_atlas = true;
        self.frames.runs_on_card = Some(crate::desktop::media::fill::is_ready);
        let missing = std::cell::RefCell::new(missing);
        let (elements, assets, sprites) = (&mut self.elements, &mut self.assets, &mut self.sprites);
        elements.turn += 1;
        let turn = elements.turn;
        let stands_in = pictures.stands_in.clone();
        let accent = packed(snapshot.layout.theme.token("accent"), 1.);
        let pictures = std::cell::RefCell::new(pictures);
        let updated =
            self.frames
                .prepare_with_panel_images(
                    snapshot,
                    scale,
                    capture || !crate::desktop::window::plays_scenes(),
                    |instance, backing, previous| {
                        texture(
                            snapshot, instance, [scale, backing], capture, stands_in.clone(),
                            &mut missing.borrow_mut(), previous,
                        ).map(Some)
                    },
                    |name| {
                        let image = pictures.borrow_mut().sprite_image(name);
                        awaiting |= image.awaits_sprite();
                        sprites.hold(name, image);
                        NamedPictures::sprite(image).and_then(|(w, h, rgba)| PanelTexture::sprite(w, h, rgba).ok())
                    },
                    |asked| {
                        if let Some(size) = asked.asset {
                            let image = pictures.borrow_mut().texture(asked.id, size, scale, accent);
                            return Ok(Some(app_picture(assets, asked, image, turn)));
                        }
                        match elements.texture(snapshot, asked, scale, capture, stands_in.clone(), hosts) {
                            Err((name, error)) if capture => {
                                **missing.borrow_mut() = Some(name);
                                Err(error)
                            }
                            found => Ok(found.unwrap_or_default()),
                        }
                    },
                )?;
        if awaiting { self.frames.await_sprite(); }
        if self.textures.first().is_some_and(|(texture, _)| texture.handle().is_err()) {
            self.textures.clear();
            self.uploaded = false;
        }
        if !updated {
            elements.turn -= 1;
            if self.uploaded {
                return Ok(());
            }
        }
        elements.close();
        assets.retain(|held| held.turn == elements.turn);
        self.uploaded = false;
        effects.clear();
        let mut programs_changed = false;
        for (index, effect) in self.frames.effects().iter().enumerate() {
            let changed = self.programs.get(index).is_none_or(|program| program.words != effect.words);
            if changed {
                self.programs.truncate(index);
                self.programs.push(Program {
                    id: shader_fill::loom_program_open(&effect.words),
                    words: effect.words.clone(),
                });
            }
            let program = self.programs[index].id;
            if program > 0 && shader_fill::loom_program_cost(program) <= MOST_EFFECT_WORK {
                programs_changed |= changed;
                effects.push(SceneEffect {
                    name: effect.name.clone(),
                    program,
                    words: effect.words.as_slice().into(),
                    reaches: effect.reaches,
                    inputs: effect.inputs.clone(),
                });
            }
        }
        self.programs.truncate(self.frames.effects().len());
        handles.clear();
        shader_text.clear();
        self.shader_blocks.clear();
        if let Some(scene) = snapshot.display.drawing() {
            for cmd in &scene.commands {
                let Step::Shader { shell, shader } = cmd.step else {
                    continue;
                };
                let program = scene.shaders.get(shader as usize).ok_or(Error::Index)?;
                if &*program.name != "atlas" || program.textures[0].is_some() {
                    continue;
                }
                let (Some(atlas), Some(instances)) = (
                    program.glyph_atlas.as_ref().filter(|spec| !spec.outline),
                    program.instances.as_deref(),
                ) else {
                    continue;
                };
                let arg = program.arguments[0];
                let ink = if arg[3] > 0. {
                    arg.map(f64::from)
                } else {
                    [1., 1., 1., 1.]
                };
                let tint = packed(ink, 1.);
                let face = atlas_face(atlas, tint);
                let mut glyph_handles: std::collections::HashMap<&str, u32> = std::collections::HashMap::new();
                let mut lines = Vec::new();
                for instance in instances {
                    let v = instance.values;
                    let scale = f64::from(v[4]);
                    let opacity = f64::from(v[6]).clamp(0., 1.);
                    if opacity <= 0.
                        || scale != 1.
                        || v[2] != 0.
                        || v[3] != 0.
                        || v[5] != 0.
                        || !v[..7].iter().all(|c| c.is_finite() && f64::from(*c).abs() <= 1_000_000.)
                    {
                        continue;
                    }
                    let glyph = if let Some(name) = instance.glyph.as_deref() {
                        if !atlas.glyphs.iter().any(|known| &**known == name) {
                            continue;
                        }
                        name
                    } else {
                        let Some(name) = atlas.glyphs.get(usize::from(instance.cell)) else {
                            continue;
                        };
                        &**name
                    };
                    let block = if let Some(&handle) = glyph_handles.get(glyph) {
                        handle
                    } else {
                        let shaped = super::desktop_counter::single(glyph, face, 0.)?;
                        let handle = shaped.handle();
                        self.shader_blocks.push(shaped);
                        glyph_handles.insert(glyph, handle);
                        handle
                    };
                    lines.push(TextLine {
                        block,
                        line: 0,
                        x: (shell.frame.x + f64::from(v[0])) as f32,
                        baseline: (shell.frame.y + f64::from(v[1])) as f32,
                        scale: 1.,
                        opacity: opacity as f32,
                        tint: Some(tint),
                    });
                }
                if !lines.is_empty() {
                    shader_text.push((cmd.instance, lines));
                }
            }
        }
        let refines = self.frames.refining();
        let in_strips = std::mem::replace(&mut self.refined, refines) || refines;
        let images = self.frames.images();
        for (index, image) in images.iter().enumerate() {
            let [w, h] = [image.width as u32, image.height as u32];
            let show = |texture: &DecodedPicture| match &image.program {
                Some(program) => texture.run(program),
                None if in_strips => texture.replace_in_strips(w, h, &image.pixels),
                None => texture.replace(w, h, &image.pixels),
            };
            if let Some((texture, shown)) = self.textures.get_mut(index) {
                if !Arc::ptr_eq(shown, &image.pixels) {
                    show(texture)?;
                    *shown = image.pixels.clone();
                }
            } else {
                let texture = DecodedPicture::create();
                show(&texture)?;
                self.textures.push((texture, image.pixels.clone()));
            }
            handles.push((image.instance, self.textures[index].0.handle()?));
        }
        self.textures.truncate(images.len());
        self.uploaded = true;
        if !handles.is_empty() || !shader_text.is_empty() || programs_changed {
            self.generation = self.generation.wrapping_add(1);
        }
        Ok(())
    }
}

struct PanelStage(Stage);

impl Drop for PanelStage {
    fn drop(&mut self) {
        swap(&mut self.0);
    }
}

impl HeldTexture {
    fn draw(
        &mut self,
        snapshot: &Snapshot<'_, '_>,
        element: u32,
        scale: f64,
        capture: bool,
        stands_in: Option<StandIns>,
        depth: usize,
        hosts: TextureHosts<'_>,
    ) -> Result<Option<panel::PanelPicture>, (String, Error)> {
        let failed = |error| ("element texture".to_owned(), error);
        let Some(size) = self.display.show_texture(snapshot.layout, element, Grid { factor: 1., backing: scale }) else {
            return Err(failed(Error::Limit));
        };
        let [width, height] = [size.width, size.height].map(|side| (side * scale).ceil());
        if !(width >= 1. && height >= 1.) || !FillPicture::fits(width as usize, height as usize) {
            return Ok(None);
        }
        if !hosts.guarded.is_empty() {
            let paint = loom_render::page_paint::PagePaint::new(snapshot.session);
            for media in paint.presented_media(snapshot.layout, &self.display) {
                if hosts.guarded.contains(&media.map_err(failed)?.0.instance) { return Ok(None); }
            }
        }
        if holds_scene(&self.display) {
            return Err(failed(Error::Resource));
        }
        if self.page.empty_secret_host != capture {
            self.page = NativePage { empty_secret_host: capture, ..NativePage::default() };
        }
        self.page.scenes.elements.depth = depth + 1;
        self.page.pictures.stands_in = stands_in;
        let inner = Snapshot { display: &self.display, ..*snapshot };
        self.page.prepare_resources(&inner, super::window_active(&inner, capture), capture, Some(hosts))?;
        let prepared = self.page.resources.scene(&inner, Prepared {
            hosted: hosts.pages,
            hosted_parts: hosts.parts,
            hosted_pictures: hosts.pictures,
            hosted_samplings: hosts.samplings,
            ..Default::default()
        });
        let mut stage = PanelStage(Stage { scale: scale as f32, ..Stage::default() });
        swap(&mut stage.0);
        self.panel.begin((width / scale) as f32, (height / scale) as f32);
        let mut batch = Batch::new(DisplayList::default(), false);
        runtime_batch::submit(prepared.frame(), &mut batch, None).map_err(failed)?;
        Ok(self.panel.finish(scale as f32))
    }
}

impl ElementTextures {
    fn bytes(&self) -> usize {
        self.held.iter().filter_map(|held| held.picture.as_ref()).map(FillPicture::bytes).sum()
    }

    fn texture(
        &mut self,
        snapshot: &Snapshot<'_, '_>,
        asked: NamedTexture<'_>,
        scale: f64,
        capture: bool,
        stands_in: Option<StandIns>,
        hosts: TextureHosts<'_>,
    ) -> Result<Option<ShownTexture>, (String, Error)> {
        let Some(element) = loom_render::runtime::texture_source(snapshot, asked.consumer, asked.id).filter(|_| self.depth < MOST_NESTED_TEXTURES)
        else {
            return Ok(None);
        };
        let source = snapshot.layout.identity(element).0;
        let known = self.held.iter().position(|held| held.source == source && held.is_reduced == asked.is_reduced);
        let at = known.unwrap_or_else(|| {
            self.held.push(HeldTexture {
                source,
                is_reduced: asked.is_reduced,
                display: Display::default(),
                page: NativePage::default(),
                panel: panel::KeptPanel::default(),
                picture: None,
                turn: 0,
                changed: None,
            });
            self.held.len() - 1
        });
        let held = &mut self.held[at];
        let mut is_moving = false;
        if held.turn != self.turn {
            held.turn = self.turn;
            match held.draw(snapshot, element, scale, capture, stands_in, self.depth, hosts) {
                Ok(Some(panel::PanelPicture::Unchanged)) => {}
                Ok(Some(panel::PanelPicture::Drawn(width, height, rgba))) => {
                    held.picture = FillPicture::new(width, height, &rgba, asked.is_reduced);
                    is_moving = held.changed.is_some_and(|changed| changed + 1 >= self.turn);
                    held.changed = Some(self.turn);
                }
                failed => {
                    (held.picture, held.panel) = Default::default();
                    failed?;
                }
            }
            let mut bytes = self.bytes();
            if bytes > MOST_TEXTURE_BYTES {
                for held in self.held.iter_mut().filter(|held| held.turn != self.turn) {
                    if bytes <= MOST_TEXTURE_BYTES { break; }
                    bytes -= held.picture.as_ref().map_or(0, FillPicture::bytes);
                    (held.picture, held.panel) = Default::default();
                }
                if bytes > MOST_TEXTURE_BYTES {
                    (self.held[at].picture, self.held[at].panel) = Default::default();
                }
            }
        }
        #[cfg(test)]
        assert!(self.bytes() <= MOST_TEXTURE_BYTES);
        Ok(self.held[at].picture.clone().map(|picture| ShownTexture { picture: Some(picture), is_moving, is_awaited: false }))
    }

    fn close(&mut self) {
        self.held.retain(|held| held.turn == self.turn);
    }
}

fn app_picture(assets: &mut Vec<HeldAsset>, asked: NamedTexture<'_>, image: Option<(u32, u32)>, turn: u64) -> ShownTexture {
    let Some(image) = image else { return ShownTexture { is_awaited: true, ..ShownTexture::default() } };
    let is_same = |held: &HeldAsset| held.name == asked.id && held.is_reduced == asked.is_reduced;
    let mut at = assets.iter().position(|held| is_same(held) && held.image == image);
    let mut is_awaited = false;
    if at.is_none() {
        let size @ [width, height] = dimensions(image.0);
        let fits = FillPicture::fits(width, height);
        let pixels = if fits { copy(image.0, size) } else { None };
        is_awaited = pixels.is_none() && (fits || width == 0 || height == 0);
        if is_awaited {
            at = assets.iter().rposition(is_same);
        } else {
            let picture = pixels.and_then(|mut pixels| {
                pixels.as_chunks_mut::<4>().0.iter_mut().for_each(|pixel| pixel.swap(0, 2));
                FillPicture::new(width, height, &pixels, asked.is_reduced)
            });
            at = Some(assets.len());
            assets.push(HeldAsset { name: asked.id.to_owned(), is_reduced: asked.is_reduced, image, picture, turn });
        }
    }
    let picture = at.and_then(|at| {
        assets[at].turn = turn;
        assets[at].picture.clone()
    });
    ShownTexture { picture, is_moving: false, is_awaited }
}

fn holds_scene(display: &Display) -> bool {
    let is_scene = |step| matches!(step, Step::Control { kind: Kind::Scene3D, .. });
    display.drawing().is_some_and(|drawing| drawing.commands.iter().any(|command| is_scene(command.step)))
}

fn texture(
    snapshot: &Snapshot<'_, '_>,
    instance: usize,
    [scale, backing]: [f64; 2],
    capture: bool,
    stands_in: Option<StandIns>,
    missing: &mut Option<String>,
    previous: Option<&Arc<PanelImage>>,
) -> Result<Arc<PanelImage>, Error> {
    let grid = Grid {
        factor: 1.,
        backing,
    };
    let display = Display::panel(snapshot.layout, instance, grid).ok_or(Error::Resource)?;
    if holds_scene(&display) {
        return Err(Error::Resource);
    }
    let (size, _) = display.surface().ok_or(Error::Surface)?;
    let inner = Snapshot {
        display: &display,
        ..*snapshot
    };
    let mut page = NativePage::default();
    page.pictures.stands_in = stands_in;
    page.prepare_resources(&inner, super::window_active(&inner, capture), capture, Some(TextureHosts::default()))
        .map_err(|(name, error)| {
            *missing = Some(name);
            error
        })?;
    if page.guarded {
        return Err(Error::Resource);
    }
    let prepared = page.resources.scene(&inner, Prepared::default());
    let mut stage = PanelStage(Stage {
        scale: scale as f32,
        ..Stage::default()
    });
    swap(&mut stage.0);
    panel::loom_panel_begin(size.width as f32, size.height as f32);
    let mut batch = Batch::new(DisplayList::default(), false);
    runtime_batch::submit(prepared.frame(), &mut batch, None)?;
    let key = previous.map(|image| {
        (
            image.key.as_slice(),
            [image.texture.width() as u32, image.texture.height() as u32],
        )
    });
    let (picture, key) = panel::finish_image(backing as f32, key).ok_or(Error::Resource)?;
    match picture {
        panel::PanelPicture::Unchanged => previous.cloned().ok_or(Error::Resource),
        panel::PanelPicture::Drawn(w, h, pixels) => {
            let texture = PanelTexture::new(w, h, pixels).map_err(|_| Error::Resource)?;
            Ok(Arc::new(PanelImage { texture, key }))
        }
    }
}

fn glyph_mask(c: char, size: [usize; 2], bold: bool) -> Option<Vec<u8>> {
    letter(c, size, || draw_letter(c, size, bold))
}

fn draw_letter(c: char, [width, height]: [usize; 2], bold: bool) -> Option<Vec<u8>> {
    use crate::desktop::{glass, text};
    use icu_properties::{
        CodePointMapData,
        props::{GeneralCategory, GeneralCategoryGroup},
    };
    let unseen = GeneralCategoryGroup::Other.union(GeneralCategoryGroup::Separator);
    if unseen.contains(CodePointMapData::<GeneralCategory>::new().get(c)) {
        return None;
    }
    let mut face = super::resources::Face {
        family: super::desktop_text::monospaced(),
        size: 10.,
        weight: if bold { 600. } else { 500. },
        flags: 0,
        color: u32::MAX,
    };
    let probe = text::batch::metrics(face);
    let clusters = text::batch::shape("M", face, 0.);
    if probe.ascent <= 0. || clusters.len() != 1 {
        return None;
    }
    let advance = (clusters[0].advance / 10.).max(0.4);
    let line = ((probe.ascent + probe.descent) / 10.).max(0.8);
    face.size = (width as f32 / advance).min(height as f32 / line).max(1.);
    let metrics = text::batch::metrics(face);
    let baseline =
        height as f32 - ((height as f32 - metrics.ascent + metrics.descent) / 2.).round();
    let mut buf = [0; 4];
    let made = glass::label_mask(
        c.encode_utf8(&mut buf),
        face.family,
        face.size,
        face.weight,
        0,
        1.,
        [0., baseline],
        true,
    );
    let (w, h) = (made.width as usize, made.height as usize);
    if !(1..=512).contains(&w) || !(1..=512).contains(&h) || !(0.0..=512.).contains(&made.advance) {
        return None;
    }
    let x = made.x as i64 + ((width as f32 - made.advance) / 2.).round() as i64;
    let y = made.y as i64;
    let (left, right) = (x.max(0), (x + w as i64).min(width as i64));
    let (top, bottom) = (y.max(0), (y + h as i64).min(height as i64));
    if left >= right || top >= bottom {
        return None;
    }
    let mut pixels = vec![0; w * h];
    if !glass::loom_label_mask_read(pixels.as_mut_slice().into()) {
        return None;
    }
    let mut cell = vec![0; width * height];
    let n = (right - left) as usize;
    for row in top..bottom {
        let start = (row - y) as usize * w + (left - x) as usize;
        let to = row as usize * width + left as usize;
        cell[to..to + n].copy_from_slice(&pixels[start..start + n]);
    }
    Some(cell)
}

struct InkMask {
    x: i32,
    y: i32,
    width: usize,
    height: usize,
    bytes: Vec<u8>,
    bounds: [f64; 4],
}

fn glyph_ink(
    glyph: &str,
    face: Face<'_>,
    scale: f64,
    centered: bool,
    advance: f64,
) -> Option<InkMask> {
    use crate::desktop::glass;
    let start = if centered { (-advance / 2.) as f32 } else { 0. };
    let made = glass::label_mask(
        glyph,
        face.family,
        face.size,
        face.weight,
        face.flags,
        scale as f32,
        [start, 0.],
        true,
    );
    let (w, h) = (made.width as usize, made.height as usize);
    if w == 0 || h == 0 {
        return None;
    }
    let mut bytes = vec![0; w * h];
    if !glass::loom_label_mask_read(bytes.as_mut_slice().into()) {
        return None;
    }
    let edge = glass::label_mask(
        glyph,
        face.family,
        face.size,
        face.weight,
        face.flags,
        8.,
        [start, 0.],
        true,
    );
    if edge.width == 0 || edge.height == 0 {
        return None;
    }
    Some(InkMask {
        x: made.x,
        y: made.y,
        width: w,
        height: h,
        bytes,
        bounds: [
            f64::from(edge.x) / 8.,
            f64::from(edge.y) / 8.,
            f64::from(edge.width) / 8.,
            f64::from(edge.height) / 8.,
        ],
    })
}

fn blit_ink(
    alpha: &mut [u8],
    atlas_width: usize,
    cell: [usize; 4],
    origin: [f64; 2],
    ink: &InkMask,
) {
    let x = ink.x + origin[0].round() as i32;
    let y = ink.y + origin[1].round() as i32;
    let cw = cell[2] as i32;
    let ch = cell[3] as i32;
    for row in 0..ink.height {
        let dy = y + row as i32;
        if dy < 0 || dy >= ch {
            continue;
        }
        for col in 0..ink.width {
            let dx = x + col as i32;
            if dx < 0 || dx >= cw {
                continue;
            }
            let dst = (cell[1] + dy as usize) * atlas_width + cell[0] + dx as usize;
            alpha[dst] = ink.bytes[row * ink.width + col];
        }
    }
}

fn atlas_face(spec: &ShaderGlyphAtlas, color: u32) -> Face<'static> {
    let font = PageFont {
        style: spec.style.as_deref(),
        size: spec.size.map(f64::from),
        weight: spec.weight.as_deref(),
        design: spec.design.as_deref(),
        digits: spec.digits,
        ..PageFont::default()
    };
    let features = spec.features.iter().map(|tag| &**tag).collect::<Vec<_>>();
    Face {
        color,
        ..super::desktop_text::featured(&font, &features)
    }
}

struct Glyph {
    name: Arc<str>,
    ink: Option<InkMask>,
}

pub(crate) struct DesktopAtlasPlan(Plan<Glyph>);

impl DesktopAtlasPlan {
    pub(crate) fn render(self) -> GlyphAtlas {
        let plan = self.0;
        let (width, height) = (plan.width(), plan.height());
        let mut alpha = vec![0_u8; width * height];
        let (by_glyph, ordered) = plan.cells(|i, glyph| {
            if let Some(ink) = &glyph.ink {
                let [x, y] = plan.position(i);
                let [left, top, ..] = plan.entries[i].outline.unwrap_or_default();
                blit_ink(
                    &mut alpha, width, [x, y, plan.cell[0], plan.cell[1]],
                    [plan.origin[0] as f64 - left * plan.scale, plan.origin[1] as f64 - top * plan.scale],
                    ink,
                );
            }
            glyph.name.clone()
        });
        GlyphAtlas { width, height, alpha: alpha.into(), by_glyph, ordered }
    }
}

fn glyph_atlas(spec: &ShaderGlyphAtlas, raw_scale: f64) -> Option<GlyphAtlas> {
    let face = atlas_face(spec, u32::MAX);
    make_atlas(&spec.glyphs, spec.outline, raw_scale, face).map(DesktopAtlasPlan::render)
}

fn make_atlas(
    glyphs: &[Arc<str>],
    outline: bool,
    raw_scale: f64,
    face: Face<'_>,
) -> Option<DesktopAtlasPlan> {
    use crate::desktop::text;
    let scale = glyph_atlas::scale(raw_scale)?;
    let [ascent, descent] = if outline {
        [0., 0.]
    } else {
        let metrics = text::batch::metrics(face);
        [f64::from(metrics.ascent), f64::from(metrics.descent)]
    };
    let measured = glyphs.iter().map(|name| {
        let clusters = text::batch::shape(name.as_ref(), face, 0.);
        let advance = clusters.iter().map(|c| f64::from(c.advance)).sum();
        let ink = if clusters.is_empty() || clusters.iter().any(|c| c.color) {
            None
        } else {
            glyph_ink(name, face, scale, outline, advance)
        };
        let bounds = ink.as_ref().map(|mask| {
            let [x, y, w, h] = mask.bounds;
            if outline { mask.bounds } else { [x, -(y + h), w, h] }
        });
        (Glyph { name: name.clone(), ink }, Measurement { ink: bounds, advance, ascent, descent })
    });
    Plan::new(scale, outline, measured).map(DesktopAtlasPlan)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::{
        media::{loom_image_stamp, reset, tests::{Photo, exclusive, wait_until}},
        stage::runtime_render::DesktopMeasurer,
        text,
    };
    use loom_render::{
        list::Trust,
        runtime::{Page, PageSurface, Size},
    };

    #[test]
    fn the_letters_of_an_atlas_have_the_font_that_it_names() {
        let atlas = |style: Option<&str>, size, digits, features: &[&str]| {
            let features = features.iter().map(|&tag| tag.into()).collect();
            let spec = ShaderGlyphAtlas {
                glyphs: Arc::new([]),
                size,
                weight: None,
                style: style.map(Into::into),
                design: None,
                features,
                digits,
                outline: false,
            };
            let face = atlas_face(&spec, 7);
            (
                face.size,
                face.weight,
                face.flags & 0xffff,
                face.flags >> 16 != 0,
                face.color,
            )
        };
        assert_eq!(
            atlas(Some("title"), None, true, &[]),
            (20., 600., 8, false, 7)
        );
        assert_eq!(
            atlas(None, Some(9.), false, &["zero"]),
            (9., 400., 0, true, 7)
        );
    }

    fn texture_document(body: &str) -> Vec<u8> {
        use loom_compiler::{Options, Trust as CompileTrust, libraries::Libraries};
        let options = Options {
            trust: CompileTrust::App, prelude: None, libraries: &Libraries::standard(),
            resolver: None, source_id: None, lints: false, pixels: false,
        };
        let source = format!(r#"
shader paint """
LOOM_FILL(paint) {{ return half4(inputs.sample0(position / u.size)); }}
"""
shader wide """
LOOM_FILL(wide) {{ return half4(inputs.sample0(position / u.size * float2(2.0, 1.0))); }}
"""
{body}
"#);
        loom_compiler::compile(&source, &options).unwrap().document.encoded().unwrap()
    }

    #[test]
    fn one_picture_is_shared_until_its_color_size_or_use_changes() {
        use loom_render::runtime::{PageEvent, SlotId, StateInput};
        let _guard = exclusive();
        let data = texture_document(r##"
state far = false
state shows = true
state side = 10
HStack(spacing: 0) {
    ZStack { Rect().fill(far ? "#00FF00" : "#FF0000").frame(width: side, height: 10) }.frame(width: 20, height: 20).id("art")
    if shows {
        MetalView("paint", textures: [["element": "art"]]).frame(width: 20, height: 20)
        MetalView("wide", textures: [["element": "art"]]).frame(width: 20, height: 20)
    }
}
"##);
        let mut host = DesktopMeasurer::new(1.);
        let surface = PageSurface { viewport: Size { width: 60., height: 20. }, renders_frames: true, ..Default::default() };
        let mut page = Page::open_bytes(&data, Trust::App, &[], &[], surface, &mut host).unwrap();
        let mut native = NativePage::default();
        let mut drawn = 0;
        let mut time = 0.;
        let mut paint = |frames: usize, event: Option<PageEvent<'_>>| {
            let mut open = 0;
            for index in 0..frames {
                time += 1. / 60.;
                let events = if index == 0 { event.as_slice() } else { &[] };
                let snapshot = page.step(events, &[], PageSurface { now: time, ..surface }, &mut host).unwrap();
                let previous = native.scenes.elements.turn;
                native.prepare(&snapshot, |_| false).unwrap();
                let textures = &native.scenes.elements;
                open = textures.held.len();
                if previous != textures.turn {
                    drawn += textures.held.iter().filter(|held| held.changed == Some(textures.turn)).count();
                }
            }
            [drawn, open]
        };
        assert_eq!(paint(5, None), [1, 1]);
        assert_eq!(paint(5, Some(PageEvent::Set(SlotId(0), StateInput::Bool(true)))), [2, 1]);
        assert_eq!(paint(5, Some(PageEvent::Set(SlotId(2), StateInput::Double(12.)))), [3, 1]);
        assert_eq!(paint(303, Some(PageEvent::Set(SlotId(1), StateInput::Bool(false)))), [3, 0]);
        assert_eq!(paint(2, Some(PageEvent::Set(SlotId(1), StateInput::Bool(true)))), [4, 1]);
    }

    #[test]
    fn nine_mipmapped_pictures_fit_six_and_then_four() {
        use loom_render::runtime::{PageEvent, SlotId, StateInput};
        let _guard = exclusive();
        let data = texture_document(r##"
state from = 0
ZStack {
    for i in range(9) { Rect().fill(i % 2 == 0 ? "#FF0000" : "#0000FF").frame(width: 1000, height: 1000).id("art\(i)") }
    for i in range(9) { if i >= from { MetalView("paint", textures: [["element": "art\(i)", "filter": "trilinear"]]).frame(width: 20, height: 20) } }
}
"##);
        let mut host = DesktopMeasurer::new(1.);
        let surface = PageSurface { viewport: Size { width: 1000., height: 1000. }, renders_frames: true, ..Default::default() };
        let mut page = Page::open_bytes(&data, Trust::App, &[], &[], surface, &mut host).unwrap();
        let mut native = NativePage::default();
        for frame in 0..7 {
            let from = if frame < 3 { 0 } else { 5 };
            let events = [PageEvent::Set(SlotId(0), StateInput::Int(from))];
            let snapshot = page.step(&events, &[], PageSurface { now: f64::from(frame) / 60., ..surface }, &mut host).unwrap();
            native.prepare(&snapshot, |_| false).unwrap();
            let held = &native.scenes.elements.held;
            let open = held.iter().filter(|item| item.picture.is_some()).count();
            assert!(native.scenes.elements.bytes() <= 32 << 20);
            if frame == 2 { assert_eq!([held.len(), open], [9, 6]); }
            if frame == 6 { assert_eq!([held.len(), open], [4, 4]); }
        }
    }

    #[test]
    fn a_letter_of_a_scene_fits_its_cell_and_keeps_its_baseline() {
        let _guard = exclusive();
        text::install(text::tests::bundled());
        assert_eq!(glyph_mask(' ', [6, 10], false), Some(vec![0; 60]));
        for c in ['\0', '\n', '\u{378}', '\u{200d}', '\u{1f600}'] {
            assert_eq!(glyph_mask(c, [12, 20], false), None, "{c:?}");
        }
        for size in [[1, 10], [6, 0], [257, 12], [12, 257], [usize::MAX; 2]] {
            assert_eq!(glyph_mask(' ', size, false), None, "{size:?}");
        }
        let top = |c| glyph_mask(c, [18, 30], false).unwrap().iter().position(|&a| a > 0).unwrap() / 18;
        assert!(top('.') > top('-'));
        for (c, size, bold) in [('#', [6, 10], false), ('\u{2248}', [12, 20], true), ('M', [8, 32], true)] {
            let mask = glyph_mask(c, size, bold).unwrap();
            assert_eq!(mask.len(), size[0] * size[1]);
            assert!(mask.iter().any(|&a| a != 0), "{c}");
        }
    }

    #[test]
    fn only_a_moving_source_repaints_each_frame() {
        let _guard = exclusive();
        let still = r##"
HStack(spacing: 0) {
    ZStack {
        HStack(spacing: 0) {
            Rect().fill("#FF0000").frame(width: 10, height: 20)
            Rect().fill("#0000FF").frame(width: 10, height: 20)
        }.frame(width: 20, height: 20).id("art")
    }.opacity(0)
    MetalView("paint", textures: [["element": "art"]]).frame(width: 20, height: 20)
}
"##;
        let moving = r##"
shader pulse """
LOOM_FILL(pulse) { return half4(half(fract(u.time * 7.0)), 0.0h, 0.0h, 1.0h); }
"""
HStack(spacing: 0) {
    ZStack { MetalView("pulse", animated: true).frame(width: 20, height: 20) }.id("art")
    MetalView("paint", textures: [["element": "art"]]).frame(width: 20, height: 20)
}
"##;
        for (body, expected) in [(still, [0, 1]), (moving, [4, 4])] {
            let data = texture_document(body);
            let mut host = DesktopMeasurer::new(1.);
            let surface = PageSurface { viewport: Size { width: 40., height: 20. }, renders_frames: true, ..Default::default() };
            let mut page = Page::open_bytes(&data, Trust::App, &[], &[], surface, &mut host).unwrap();
            let mut native = NativePage::default();
            let mut redraws = 0;
            let mut wakes = 0;
            for step in 1..=4 {
                let snapshot = page.step(&[], &[], PageSurface { now: f64::from(step) / 60., ..surface }, &mut host).unwrap();
                let previous = native.scenes.elements.turn;
                native.prepare(&snapshot, |_| false).unwrap();
                let textures = &native.scenes.elements;
                assert_eq!(textures.held.len(), 1);
                redraws += usize::from(previous != textures.turn && textures.held[0].changed == Some(textures.turn));
                wakes += usize::from(snapshot.moves_on || native.plays());
            }
            assert_eq!([wakes, redraws], expected);
        }
    }

    #[test]
    fn a_picture_of_the_app_is_read_once_until_it_changes() {
        let _guard = exclusive();
        let shown = |color| DecodedPicture::rgba(1, 1, color).unwrap();
        let (red, blue) = (shown(&[255, 0, 0, 255]), shown(&[0, 0, 255, 255]));
        let mut assets = Vec::new();
        let asked = NamedTexture { consumer: 0, id: "gift", is_reduced: false, asset: Some([1.; 2]) };
        let mut read = |asked, picture: &DecodedPicture, stamp| {
            app_picture(&mut assets, asked, Some((picture.handle().unwrap(), stamp)), 1).picture.unwrap()
        };
        let first = read(asked, &red, 1);
        assert_eq!(first, read(asked, &red, 1));
        assert_ne!(first, read(asked, &red, 2));
        assert_ne!(first, read(asked, &blue, 1));
        assert_ne!(first, read(NamedTexture { is_reduced: true, ..asked }, &red, 1));
        assert_eq!(assets.len(), 4);
    }

    #[test]
    fn a_picture_that_is_not_there_yet_is_asked_for_again_and_the_last_one_stays() {
        let _guard = exclusive();
        reset();
        let photo = Photo::new("texture", 80, 60);
        let mut assets = Vec::new();
        let asked = NamedTexture { consumer: 0, id: "gift", is_reduced: false, asset: Some([1.; 2]) };
        let mut turn = 0;
        let mut shown = |id: Option<u32>| {
            turn += 1;
            let found = app_picture(&mut assets, asked, id.map(|id| (id, loom_image_stamp(id))), turn);
            (found.picture, found.is_awaited)
        };
        assert_eq!(shown(None), (None, true));
        let file = photo.open();
        assert_eq!(shown(Some(file)), (None, true));
        wait_until(|| !shown(Some(file)).1);
        let first = shown(Some(file));
        assert!(first.0.is_some() && !first.1);
        let next = DecodedPicture::create();
        assert_eq!(shown(next.handle().ok()), (first.0.clone(), true));
        next.replace(1, 1, &[0, 0, 255, 255]).unwrap();
        let second = shown(next.handle().ok());
        assert!(second.0.is_some() && second != first && !second.1);
        let large = DecodedPicture::rgba(2048, 513, &vec![0; 2048 * 513 * 4]).unwrap();
        assert_eq!(shown(large.handle().ok()), (None, false));
        drop((next, large));
        reset();
    }

    #[test]
    fn panel_texture_uses_page_scale_for_radial_gradients() {
        let _guard = exclusive();
        let hex = "4c4f4f4d0600130006636f6c6f72730573746f707304747970650923303030303030363609233030303030303238092330303030303030300672616469616c046b696e640570616e656c046d6f646505776964746807746578747572650663616d65726107736861646f7773046361736508706f736974696f6e0473697a65056f7274686f05030102030108020a0b020d0e030f10110000000000031200034b000800060305040505050606030300047b14ae47e17ad43f04c3f5285c8fc2e53f05070a000384010b0003840100020002a30008010509a5000802050c03040100180004a2000803080405120603030003000314030801a500020a000380020b000380020101020000070000";
        let data: Vec<u8> = (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
            .collect();
        let mut measure = DesktopMeasurer::new(2.);
        let surface = PageSurface {
            viewport: Size { width: 128., height: 128. },
            grid: Grid { factor: 1., backing: 2. },
            ..PageSurface::default()
        };
        let page = Page::open_bytes(&data, Trust::App, &[], &[], surface, &mut measure).unwrap();
        let snapshot = page.snapshot().unwrap();
        let instance = (0..snapshot.session.instances().len())
            .find(|&i| {
                Display::panel(snapshot.layout, i, Grid { factor: 1., backing: 2. })
                    .and_then(|d| d.drawing().map(|s| !s.commands.iter().any(|c| matches!(c.step, Step::Control { kind: Kind::Scene3D, .. }))))
                    == Some(true)
            })
            .unwrap();
        let mut missing = None;
        let at_page_scale = texture(
            &snapshot,
            instance,
            [2., 2.],
            true,
            None,
            &mut missing,
            None,
        )
        .unwrap();
        let at_unit_scale = texture(
            &snapshot,
            instance,
            [1., 2.],
            true,
            None,
            &mut missing,
            None,
        )
        .unwrap();
        assert_eq!(
            [
                at_page_scale.texture.width(),
                at_page_scale.texture.height()
            ],
            [132, 132]
        );
        assert_ne!(at_page_scale.texture.rgba(), at_unit_scale.texture.rgba());
        let mut scenes = DesktopScenes::default();
        let mut pictures = super::super::resources::NamedPictures::default();
        let (mut handles, mut shader_text, mut effects) = (Vec::new(), Vec::new(), Vec::new());
        scenes
            .prepare(true, &snapshot, &mut pictures, &mut handles, &mut shader_text, &mut effects, &mut missing, TextureHosts::default())
            .unwrap();
        assert_eq!(handles.len(), 1);
        let prepared = scenes.frames.images()[0].pixels.clone();
        let mut expected = loom_render::scene_pictures::ScenePictures::default();
        expected
            .prepare_panels(&snapshot, 2., true, |_, _| {
                Ok(Some(at_page_scale.texture.clone()))
            })
            .unwrap();
        assert_eq!(&*prepared, &*expected.images()[0].pixels);
    }

    fn bytes(hex: &str) -> Vec<u8> {
        (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect()
    }

    fn page(data: &[u8], height: f64) -> Page<'_> {
        let surface = PageSurface { viewport: Size { width: 40., height }, ..PageSurface::default() };
        Page::open_bytes(data, Trust::App, &[], &[], surface, &mut DesktopMeasurer::new(1.)).unwrap()
    }

    fn sample_model() -> (Vec<u8>, Vec<u8>) {
        let data = bytes(concat!(
            "4c4f4f4d06000e0009696e74656e73697479046b696e64056c6967687407616d6269656e740561737365740673616d706c65",
            "056d6f64656c0663616d657261046361736508706f736974696f6e0473697a6506746172676574056f7274686f0403010203",
            "020502010804090a0b0c000000000003110001a300080003020503050400020001a30008010506050700180003a200080208",
            "03050d0603030003000308030206030300030003000a0003500b000350020001020000070000",
        ));
        let mut words = vec![0x334d4754, 1, 1, 0, 1, 1f32.to_bits(), 0, 0, 1f32.to_bits(), 0, 0.5f32.to_bits(), u32::MAX, 1, 1, 3, 1, 0, 0];
        words.extend([-1f32, -1., 0., 1., -1., 0., 0., 1., 0.].map(f32::to_bits));
        words.extend([0, 1, 2]);
        let model: Vec<u8> = words.into_iter().flat_map(u32::to_le_bytes).collect();
        (data, model)
    }

    #[test]
    fn a_model_given_for_a_picture_is_in_the_picture() {
        let _guard = exclusive();
        let (data, model) = sample_model();
        let page = page(&data, 40.);
        let snapshot = page.snapshot().unwrap();
        let drawn = |mut native: NativePage| {
            native.proof_scene(&snapshot).unwrap();
            let pixels = &native.scenes.frames.images()[0].pixels;
            pixels.as_chunks::<4>().0.iter().filter(|pixel| pixel[3] == 255).count()
        };
        assert_eq!(drawn(NativePage::default()), 0);
        assert!(drawn(NativePage::proof_with_model("sample", &model).unwrap()) > 200);
    }

    #[test]
    fn a_hosted_model_is_requested_once_per_session_and_only_while_alive() {
        use loom_bridge::scene_files::deliver;
        use std::cell::Cell;
        thread_local! { static ASKED: Cell<(usize, u64)> = const { Cell::new((0, 0)) }; }
        extern "C" fn ask(_: char_p::Raw, id: u64) {
            ASKED.set((ASKED.get().0 + 1, id));
        }

        let _guard = exclusive();
        let (data, model) = sample_model();
        let mut native = NativePage::default();
        let first = page(&data, 40.);
        let next = page(&data, 40.);
        let old = MODEL_SOURCE.replace(Some(ask));
        let snapshot = first.snapshot().unwrap();
        native.prepare(&snapshot, |_| false).unwrap();
        let id = ASKED.get().1;
        native.prepare(&snapshot, |_| false).unwrap();
        assert_eq!(ASKED.get(), (1, id));
        assert!(native.scenes.frames.images()[0].pixels.chunks_exact(4).all(|p| p[3] == 0));
        assert!(deliver(id, 0, 0, &model));
        assert!(native.scenes.assets_changed());
        native.prepare(&snapshot, |_| false).unwrap();
        assert_eq!(native.scenes.frames.models[0].0, "sample");
        assert!(native.scenes.frames.images()[0].pixels.chunks_exact(4).filter(|p| p[3] == 255).count() > 200);
        assert_eq!(ASKED.get(), (1, id));
        native.prepare(&next.snapshot().unwrap(), |_| false).unwrap();
        MODEL_SOURCE.set(old);
        assert!(native.scenes.frames.models.is_empty());
        let (count, late) = ASKED.get();
        assert_eq!(count, 2);
        assert_ne!(late, id);
        drop(native);
        assert!(!deliver(late, 0, 0, &model));
    }

    #[test]
    fn views_that_show_each_other_end_in_a_picture_where_they_end_in_the_window() {
        let _guard = exclusive();
        let data = bytes(include_str!("tests/fixtures/shown-in-turn.txt").trim_end());
        let page = page(&data, 80.);
        let snapshot = page.snapshot().unwrap();
        let (mut window, mut picture) = (NativePage::default(), NativePage::default());
        window.prepare(&snapshot, |_| false).unwrap();
        picture.proof_scene(&snapshot).unwrap();
        let shown = |native: &NativePage| native.scenes.elements.held.iter().map(|held| format!("{:?}", held.picture.as_ref().unwrap())).collect::<Vec<_>>();
        assert_eq!(shown(&window).len(), 2);
        assert!(shown(&window) == shown(&picture));
        let mut depth = 0;
        let mut inner = &picture;
        while let Some(held) = inner.scenes.elements.held.first() {
            (inner, depth) = (&held.page, depth + 1);
        }
        assert_eq!(depth, MOST_NESTED_TEXTURES);
    }

    #[cfg(feature = "capture")]
    fn sampled_element(reader: &str, child: Option<bool>, hidden: bool) -> [[u8; 4]; 2] {
        let opacity = if child.is_some() { 1 } else { 0 };
        let art = if child.is_some() {
            r#"ZStack { Media("child").frame(width: 20, height: 20) }"#
        } else {
            r##"HStack(spacing: 0) {
                Rect().fill("#FF0000").frame(width: 10, height: 20).id("red")
                Rect().fill("#0000FF").frame(width: 10, height: 20).id("blue")
            }"##
        };
        let hide = if hidden { ".hidden(true)" } else { "" };
        let source = format!(r##"
shader glaze """
LOOM_MATERIAL(glaze) {{ return half4(inputs.sample0(float2(0.75, 0.5)).rgb, 1); }}
"""
shader tint """
LOOM_COLOR_EFFECT(tint) {{ return half4(inputs.sample0(position / u.size)) * color.a; }}
"""
shader over """
LOOM_LAYER_EFFECT(over) {{ return half4(inputs.sample0(position / u.size)) * layer.sample(position).a; }}
"""
HStack(spacing: 0) {{
    ZStack {{
        {art}.frame(width: 20, height: 20).id("art"){hide}
    }}.frame(width: 20, height: 20).opacity({opacity})
    {reader}
}}.frame(width: 40, height: 20).background("#000000")
"##);
        let rgba = captured_row(&source, child);
        [25, 35].map(|x| rgba[x])
    }

    #[cfg(feature = "capture")]
    fn captured_row(source: &str, child: Option<bool>) -> [[u8; 4]; 40] {
        use super::super::{DesktopPages, Placing, Surface};
        use crate::desktop::{stage, window::tests::page_config};
        use loom_compiler::{Options, Trust as CompileTrust, libraries::Libraries};

        let _guard = exclusive();
        let options = Options {
            trust: CompileTrust::App, prelude: None, libraries: &Libraries::standard(),
            resolver: None, source_id: None, lints: false, pixels: false,
        };
        let mut config = page_config(1., 0, &[]);
        config[15..23].copy_from_slice(&40f64.to_le_bytes());
        config[24..32].copy_from_slice(&20f64.to_le_bytes());
        let open = |source: &str| {
            let document = loom_compiler::compile(source, &options).unwrap().document.encoded().unwrap();
            let page = loom_bridge::loom_page_open(document.as_ptr(), document.len(), 2, config.as_ptr(), config.len());
            assert_eq!(page.state, 0);
            page.id
        };
        let page = open(source);
        let mut pages = DesktopPages::default();
        pages.confirm_shield(true);
        let surface = Surface { width: 40., height: 20., scale: 1., effects: false };
        let placing = Placing { x: 0., y: 0., zoom: 1., opacity: 1., is_flat: false, background: 0 };
        pages.frame();
        pages.begin_at(10.);
        let hosted = child.map(|guarded| {
            let protect = if guarded { ".preventsCapture()" } else { "" };
            let id = open(&format!(r##"Rect().fill("#00FF00").frame(width: 20, height: 20){protect}"##));
            assert!(pages.child(&format!("\u{1f}{page}:child"), id, 0, false));
            id
        });
        stage::begin(stage::rect(0., 0., surface.width, surface.height), surface.scale);
        panel::loom_panel_begin(surface.width, surface.height);
        let placed = pages.place(page, surface, placing);
        let picture = panel::finish_texture(surface.scale);
        stage::end();
        if let Some(id) = hosted {
            assert!(loom_bridge::loom_bridge_free(id));
        }
        assert!(loom_bridge::loom_bridge_free(page));
        assert_eq!(placed, Ok(true));
        let (width, height, rgba) = picture.unwrap();
        assert_eq!((width, height), (40, 20));
        if child.is_some() {
            assert_eq!(rgba.as_chunks::<4>().0[10 * width + 5], [0, 255, 0, 255]);
        }
        std::array::from_fn(|x| rgba.as_chunks::<4>().0[10 * width + x])
    }

    #[cfg(feature = "capture")]
    fn fill_row(fill: &str, passes: &str) -> [[u8; 4]; 40] {
        let source = format!(r##"
shader halves """
LOOM_FILL(halves) {{ return {fill}; }}
"""
shader mirror """
LOOM_LAYER_EFFECT(mirror) {{ return layer.sample(float2(u.size.x - position.x, position.y)); }}
"""
shader interior """
LOOM_LAYER_EFFECT(interior) {{ return layer.sample(float2(clamp(u.size.x - position.x, 1.0, u.size.x - 1.0), position.y)); }}
"""
MetalView("halves", passes: [{passes}]).frame(width: 40, height: 20)
"##);
        captured_row(&source, None)
    }

    #[cfg(feature = "capture")]
    fn edge_row(passes: &str) -> [[u8; 4]; 40] {
        fill_row("position.x < u.size.x * 0.5 ? half4(1, 0, 0, 1) : half4(0, 0, 1, 1)", passes)
    }

    #[cfg(feature = "capture")]
    #[test]
    fn a_blur_keeps_its_edge_between_two_mirrors() {
        for passes in [
            r#"["blur": 3, "edge": "extend"]"#,
            r#"["shader": "mirror"], ["blur": 3, "edge": "extend"], ["shader": "mirror"]"#,
        ] {
            let row = edge_row(passes);
            assert_eq!(row[2], [255, 0, 0, 255], "{passes}");
            assert_eq!(row[37], [0, 0, 255, 255], "{passes}");
            let [red, _, blue, _] = row[19];
            assert!((110..=150).contains(&red) && (105..=145).contains(&blue), "{passes}: {:?}", row[19]);
        }
    }

    #[cfg(feature = "capture")]
    #[test]
    fn a_blur_before_the_first_mirror_follows_its_scale_and_light() {
        let row = edge_row(r#"["blur": 3, "edge": "extend"], ["shader": "mirror"]"#);
        assert_eq!(row[1], [0, 0, 255, 255]);
        let [red, _, blue, _] = row[20];
        assert!((108..=148).contains(&red) && (253..=257).contains(&(u16::from(red) + u16::from(blue))), "{:?}", row[20]);
        let scaled = edge_row(r#"["blur": [3, 0], "edge": "extend", "scale": [0.5, 0.25]], ["shader": "mirror"]"#);
        assert_eq!(scaled[1], row[1]);
        assert!(scaled[20][0] > 100 && scaled[20][2] > 80, "{:?}", scaled[20]);
        let light = edge_row(r#"["blur": 3, "edge": "extend", "linear": true], ["shader": "mirror"]"#);
        assert!(light[20][0] > red && light[20][2] > blue, "{:?}", light[20]);
    }

    #[cfg(feature = "capture")]
    #[test]
    fn a_zero_blur_keeps_the_input_and_ignores_its_rectangle_and_scale() {
        let plain = edge_row(r#"["shader": "mirror"]"#);
        let zero = edge_row(r#"["blur": 0, "within": [0, 0, 20, 20], "scale": 0.25], ["shader": "mirror"]"#);
        assert_eq!(plain, zero);
        let tiny = edge_row(r#"["blur": 0.004, "within": [0, 0, 20, 20], "scale": 0.25], ["shader": "mirror"]"#);
        assert_eq!(plain, tiny);
    }

    #[cfg(feature = "capture")]
    #[test]
    fn a_scaled_blur_counts_each_column_in_the_requested_light() {
        let stripes = "fract(position.x * 0.5) < 0.5 ? half4(0, 0, 0, 1) : half4(1, 1, 1, 1)";
        for (linear, grey) in [(false, 128u8), (true, 188u8)] {
            let passes = format!(r#"["blur": 3, "scale": 0.5, "edge": "extend", "linear": {linear}], ["shader": "mirror"]"#);
            let row = fill_row(stripes, &passes);
            assert_eq!(row[20][3], 255);
            let interior = fill_row(stripes, &passes.replace("mirror", "interior"));
            assert!(interior.iter().all(|c| c[0].abs_diff(grey) <= 6 && c[3] == 255), "{passes}: {interior:?}");
            for [red, green, blue, alpha] in row {
                let expected = (f32::from(grey) * f32::from(alpha) / 255.).round() as u8;
                assert!(alpha > 0 && red.abs_diff(expected) <= 6 && red == green && green == blue, "{passes}: {row:?}");
            }
        }
    }

    #[cfg(feature = "capture")]
    #[test]
    fn element_input_reaches_color_and_layer_effects() {
        let expected = [[255, 0, 0, 255], [0, 0, 255, 255]];
        for effect in [r#"colorEffect("tint""#, r#"layerEffect("over""#] {
            let reader = format!(r##"Rect().fill("#FFFFFF").frame(width: 20, height: 20).{effect}, textures: [["element": "art"]])"##);
            assert_eq!(sampled_element(&reader, None, false), expected, "{effect}");
        }
    }

    #[cfg(feature = "capture")]
    #[test]
    fn two_layers_with_the_same_shader_use_their_own_picture() {
        let reader = r##"HStack(spacing: 0) {
            Rect().fill("#FFFFFF").frame(width: 10, height: 20).layerEffect("over", textures: [["element": "blue"]])
            Rect().fill("#FFFFFF").frame(width: 10, height: 20).layerEffect("over", textures: [["element": "red"]])
        }"##;
        assert_eq!(sampled_element(reader, None, false), [[0, 0, 255, 255], [255, 0, 0, 255]]);
    }

    #[cfg(feature = "capture")]
    #[test]
    fn effects_do_not_sample_a_protected_child() {
        for effect in [r#"colorEffect("tint""#, r#"layerEffect("over""#] {
            let reader = format!(r##"Rect().fill("#FFFFFF").frame(width: 20, height: 20).{effect}, textures: [["element": "art"]])"##);
            assert_eq!(sampled_element(&reader, Some(true), false), [[0, 0, 0, 255]; 2], "{effect}");
            assert_eq!(sampled_element(&reader, Some(false), false), [[0, 255, 0, 255]; 2], "{effect}");
        }
    }

    #[cfg(feature = "capture")]
    const MATERIAL: &str = r#"Scene3D(camera: ["position": [0, 0, 3], "target": [0, 0, 0]]) {
        Mesh(.box).size([9, 9, 1]).material(.shader("glaze", textures: [["element": "art", "wrap": "zero"]]))
    }.frame(width: 20, height: 20)"#;

    #[cfg(feature = "capture")]
    #[test]
    fn element_input_reaches_the_material_of_a_scene() {
        assert_eq!(sampled_element(MATERIAL, None, false), [[0, 0, 255, 255]; 2]);
        assert_eq!(sampled_element(MATERIAL, None, true), [[0, 0, 0, 255]; 2]);
    }

    #[cfg(feature = "capture")]
    #[test]
    fn a_material_cannot_sample_a_protected_child() {
        assert_eq!(sampled_element(MATERIAL, Some(true), false), [[0, 0, 0, 255]; 2]);
        assert_eq!(sampled_element(MATERIAL, Some(false), false), [[0, 255, 0, 255]; 2]);
    }

    #[cfg(feature = "capture")]
    fn open_shader_page(source: &str, width: f64, scale: usize) -> u64 {
        use crate::desktop::window::tests::page_config;
        use loom_compiler::{Options, Trust as CompileTrust, libraries::Libraries};

        let options = Options {
            trust: CompileTrust::App, prelude: None, libraries: &Libraries::standard(),
            resolver: None, source_id: None, lints: false, pixels: false,
        };
        let document = loom_compiler::compile(source, &options).unwrap().document.encoded().unwrap();
        let mut config = page_config(1., 0, &[]);
        config[15..23].copy_from_slice(&width.to_le_bytes());
        config[51..59].copy_from_slice(&(scale as f64).to_le_bytes());
        let page = loom_bridge::loom_page_open(document.as_ptr(), document.len(), 2, config.as_ptr(), config.len());
        assert_eq!(page.state, 0);
        page.id
    }

    #[cfg(feature = "capture")]
    #[test]
    fn a_folded_view_with_a_blend_reuses_its_shader_fill_for_70_redraws() {
        use super::super::{DesktopPages, Placing, Surface};
        use crate::desktop::stage;

        let _guard = exclusive();
        let root = open_shader_page(r##"
shader plain """
LOOM_FILL(plain) { return half4(0, 0, 1, 1); }
"""
state shown = 1.0
ZStack {
    ZStack {
        MetalView("plain").fillWidth().fillHeight()
        ZStack { Rect().fill("#00ff00").blend("plusL") }.frame(width: 24, height: 20).opacity(shown)
    }.frame(width: 80, height: 60).rotation3D(40, axis: "y").rotation(20)
}.fillWidth().fillHeight()
"##, 100., 1);
        let mut pages = DesktopPages::default();
        let surface = Surface { width: 100., height: 100., scale: 1., effects: false };
        let placing = Placing { x: 0., y: 0., zoom: 1., opacity: 1., is_flat: false, background: 0 };
        let mut paint = || {
            pages.frame();
            pages.begin_at(10.);
            stage::begin(stage::rect(0., 0., surface.width, surface.height), surface.scale);
            let placed = pages.place(root, surface, placing);
            stage::end();
            assert_eq!(placed, Ok(true));
            let draws = loom_bridge::with_page_snapshot(root, |snapshot| {
                snapshot.display.drawing().unwrap().fill_draws.load(std::sync::atomic::Ordering::Relaxed)
            }).unwrap();
            let handles = &pages.last().unwrap().root.resources.scene_pictures;
            assert_eq!(handles.len(), 1);
            (draws, handles[0])
        };
        let first = paint();
        assert!(first.0 > 0);
        assert_eq!(paint(), first);
        for _ in 0..70 {
            assert_eq!(paint(), first);
        }
        assert!(loom_bridge::loom_bridge_free(root));
    }

    #[cfg(feature = "capture")]
    fn check_shader_planes(scale: usize, moving: bool, guarded: bool) {
        use super::super::{DesktopPages, Placing, Surface};
        use crate::desktop::stage;

        let _guard = exclusive();
        let open = |source: &str| open_shader_page(source, 200., scale);
        let root = open(r##"
ZStack(alignment: .topLeading) {
    ZStack(alignment: .topLeading) {
        ZStack(alignment: .topLeading) {
            Media("child").frame(width: 16, height: 16)
            Media("lifted").frame(width: 16, height: 16).offset(x: 20)
            Media("raised").frame(width: 16, height: 16).offset(x: 40)
        }.frame(width: 56, height: 12).clip().offset(x: 2, y: 2)
        Rect().fill("#ffffff").frame(width: 4, height: 4).offset(x: 16, y: 6)
    }.frame(width: 60, height: 16).background("#000000").id("art").offset(x: 8, y: 8)
    MetalView("paint", textures: [["element": "art"]]).frame(width: 60, height: 16).offset(x: 88, y: 8)
}.frame(width: 200, height: 100)

shader paint """
LOOM_FILL(paint) { return half4(inputs.sample0(position / u.size)); }
"""
"##);
        let motion = if moving { r#".keyframes(x: [0, 8], duration: 2, curve: "linear", repeat: true)"# } else { "" };
        let protection = if guarded { ".preventsCapture()" } else { "" };
        let child = open(&format!(r##"
ZStack(alignment: .topLeading) {{
    Rect().fill("#ff0000").frame(width: 8, height: 4).belowNatives(){motion}
    Rect().fill("#00ff00").frame(width: 8, height: 4).offset(y: 4){motion}
    Rect().fill("#0000ff").frame(width: 8, height: 8).offset(y: 8).aboveNatives(){motion}
}}.frame(width: 16, height: 16){protection}
"##));
        let mut pages = DesktopPages::default();
        pages.confirm_shield(guarded);
        let surface = Surface { width: 200., height: 100., scale: scale as f32, effects: false };
        let placing = Placing { x: 0., y: 0., zoom: 1., opacity: 1., is_flat: false, background: 0 };
        let mut mismatches = Vec::new();
        for time in [10_f64, 11.] {
            let tick = [b"LPI0".as_slice(), &time.to_le_bytes()].concat();
            for page in [root, child] {
                assert_eq!(loom_bridge::loom_page_advance(page, tick.as_ptr(), tick.len()).state, 0);
            }
            pages.frame();
            pages.begin_at(time);
            assert!(pages.child(&format!("\u{1f}{root}:child"), child, 0, false));
            assert!(pages.child(&format!("\u{1e}{child}:1:lifted"), 0, 0, false));
            assert!(pages.child(&format!("\u{1e}{child}:2:raised"), 0, 0, false));
            stage::begin(stage::rect(0., 0., surface.width, surface.height), surface.scale);
            panel::loom_panel_begin(surface.width, surface.height);
            let placed = pages.place(root, surface, placing);
            let picture = panel::finish_texture(surface.scale);
            stage::end();
            assert_eq!(placed, Ok(true));
            let (width, height, rgba) = picture.unwrap();
            assert_eq!((width, height), (200 * scale, 100 * scale));
            let pixel = |x: usize, y: usize| rgba.as_chunks::<4>().0[(y * width + x) * scale];
            let black = [0, 0, 0, 255];
            let moved = moving && time == 11.;
            assert_eq!(pixel(26, 16), [255; 4], "live marker at {time}s");
            if !guarded {
                assert_eq!(pixel(106, 16), [255; 4], "shader marker at {time}s");
            }
            for (plane, offset, y, color) in [
                ("child", 2, 11, [255, 0, 0, 255]),
                ("lifted", 22, 15, [0, 255, 0, 255]),
                ("raised", 42, 19, [0, 0, 255, 255]),
            ] {
                let samples = |origin: usize| {
                    let x = origin + offset;
                    [pixel(x + 2, y), pixel(x + 6, y), pixel(x + 10, y), pixel(x + 6, y + 2), pixel(x + 6, y + 4)]
                };
                let expected = if moved { [black, color, color, color, black] } else { [color, color, black, color, black] };
                assert_eq!(samples(8), expected, "live {plane} at {time}s");
                if guarded {
                    assert!(samples(88).iter().all(|pixel| pixel[..3] == [0; 3]), "protected {plane} at {time}s");
                } else if samples(88) != expected {
                    mismatches.push((plane, time, samples(88), expected));
                }
            }
        }
        assert!(loom_bridge::loom_bridge_free(child));
        assert!(loom_bridge::loom_bridge_free(root));
        assert!(mismatches.is_empty(), "shader input at {scale}x: {mismatches:?}");
    }

    #[cfg(feature = "capture")]
    #[test]
    fn shader_input_clips_the_child_and_lifted_and_raised_planes_at_rest_1x() {
        check_shader_planes(1, false, false);
    }

    #[cfg(feature = "capture")]
    #[test]
    fn shader_input_clips_the_child_and_lifted_and_raised_planes_at_rest_2x() {
        check_shader_planes(2, false, false);
    }

    #[cfg(feature = "capture")]
    #[test]
    fn shader_input_clips_the_moving_child_and_lifted_and_raised_planes_1x() {
        check_shader_planes(1, true, false);
    }

    #[cfg(feature = "capture")]
    #[test]
    fn shader_input_clips_the_moving_child_and_lifted_and_raised_planes_2x() {
        check_shader_planes(2, true, false);
    }

    #[cfg(feature = "capture")]
    #[test]
    fn shader_input_cannot_copy_a_protected_child_even_in_a_shielded_window() {
        check_shader_planes(1, false, true);
    }

    #[cfg(feature = "capture")]
    struct PanelShot {
        page: u64,
        pages: super::super::DesktopPages,
        drawn: u64,
    }

    #[cfg(feature = "capture")]
    const SIDE: f32 = 200.;

    #[cfg(feature = "capture")]
    fn value_text(value: &str) -> Vec<u8> {
        [&[5][..], &(value.len() as u32).to_le_bytes(), value.as_bytes()].concat()
    }

    #[cfg(feature = "capture")]
    fn value_list(items: &[Vec<u8>]) -> Vec<u8> {
        [&[6][..], &(items.len() as u32).to_le_bytes(), &items.concat()].concat()
    }

    #[cfg(feature = "capture")]
    impl PanelShot {
        fn make(source: &str) -> Self {
            let options = loom_compiler::Options {
                trust: loom_compiler::Trust::App, prelude: None, libraries: &loom_compiler::libraries::Libraries::standard(),
                resolver: None, source_id: None, lints: false, pixels: false,
            };
            let bytes = loom_compiler::compile(source, &options).unwrap().document.encoded().unwrap();
            let side = f64::from(SIDE);
            let config = [
                b"LPI1\x06\x04\0\0\0\x06\x08\0\0\0".to_vec(),
                [side, side, 10., 1., 1.].iter().flat_map(|n: &f64| [vec![4], n.to_le_bytes().to_vec()].concat()).collect(),
                [vec![3], 0_i64.to_le_bytes().to_vec(), vec![0, 3], vec![0; 8], [6, 0, 0, 0, 0].repeat(3)].concat(),
            ]
            .concat();
            let drawn = panel::panel_draws();
            let page = loom_bridge::loom_page_open(bytes.as_ptr(), bytes.len(), 2, config.as_ptr(), config.len());
            assert_eq!(page.state, 0, "{source}");
            Self { page: page.id, pages: Default::default(), drawn }
        }

        fn open(source: &str) -> Self {
            let mut shot = Self::make(source);
            shot.draw(0.);
            shot
        }

        fn advance(&self, packet: &[u8]) {
            let reply = loom_bridge::loom_page_advance(self.page, packet.as_ptr(), packet.len());
            assert_eq!((reply.state, reply.reason), (0, 0));
            loom_bridge::loom_bridge_free(reply.id);
        }

        fn send(&self, handler: &str, time: f64) {
            let number = [&[4][..], &time.to_le_bytes()].concat();
            let integer = [&[3][..], &1_i64.to_le_bytes()].concat();
            let event = value_list(&[integer, value_text(handler), value_list(&[])]);
            self.advance(&[b"LPS1LPI1".to_vec(), value_list(&[value_text("send"), number, event])].concat());
        }

        fn draw(&mut self, time: f64) {
            self.advance(&[b"LPI0".as_slice(), &time.to_le_bytes()].concat());
            self.pages.frame();
            self.pages.begin_at(time);
            let surface = super::super::Surface { width: SIDE, height: SIDE, scale: 1., effects: false };
            self.pages.draw(self.page, surface).unwrap();
            drop(self.pages.finish_frame(Default::default(), |_| None));
        }

        fn scene(&self) -> (usize, usize, Vec<u8>) {
            let [count, _, width, height] = self.pages.scene_frame(self.page, 0, &mut []).unwrap();
            assert!(count > 0);
            let mut pixels = vec![0; width * height * 4];
            self.pages.scene_frame(self.page, 0, &mut pixels).unwrap();
            (width, height, pixels)
        }

        fn pixel(&self, x: usize, y: usize) -> [u8; 4] {
            let (width, _, pixels) = self.scene();
            pixels.as_chunks::<4>().0[y * width + x]
        }

        fn bytes(&self) -> usize {
            self.pages.scene_frame(self.page, 0, &mut []).unwrap()[1]
        }

        fn drawings(&self) -> u64 {
            panel::panel_draws() - self.drawn
        }

        fn moving(&self) -> bool {
            loom_bridge::with_page_snapshot(self.page, |s| s.session.scene_moving()).unwrap()
        }
    }

    #[cfg(feature = "capture")]
    impl Drop for PanelShot {
        fn drop(&mut self) {
            loom_bridge::loom_bridge_free(self.page);
        }
    }

    #[cfg(feature = "capture")]
    fn in_scene(nodes: &str) -> String {
        format!(r##"Scene3D(camera: .ortho(size: 4, position: [0, 0, 10], target: [0, 0, 0]), background: "#000000") {{ {nodes} }}.frame(width: 200, height: 200)"##)
    }

    #[cfg(feature = "capture")]
    #[test]
    fn particle_glyphs_and_rain_draw_in_the_scene_buffer() {
        let _guard = exclusive();
        text::tests::install_bundled();
        let ink = |shot: &PanelShot| shot.scene().2.chunks_exact(4).filter(|pixel| pixel[0] > 40).count();
        let [dot, star, full, circle] = [".", "*", "#", "●"].map(|glyph| {
            let particles = format!(r#"Particles3D(count: 1, area: 0.1, life: 60, size: 3, lit: false, glyphs: "{glyph}")"#);
            ink(&PanelShot::open(&in_scene(&particles)))
        });
        assert!(dot > 50 && star > dot * 2 && full > star && circle > dot, "{dot} {star} {full} {circle}");
        let rain = in_scene("Light(.ambient, intensity: 1); weather.Rain(intensity: 0.5)");
        let shot = PanelShot::open(&format!("import weather from \"loom:weather\"\n{rain}"));
        assert!(ink(&shot) > 100);
        assert!(shot.bytes() > 200 * 200 * 4);
    }

    #[cfg(feature = "capture")]
    thread_local! { static SHEET: std::cell::Cell<Option<u32>> = const { std::cell::Cell::new(None) }; }

    #[cfg(feature = "capture")]
    extern "C" fn sheet(_: char_p::Raw, _: char_p::Raw, _: f64, _: f64, _: f64, _: u32, _: u64) -> HostPicture {
        SHEET.get().map_or(HostPicture { miss: 1, ..HostPicture::default() }, |id| HostPicture { id, borrowed: true, scale: 1., ..HostPicture::default() })
    }

    #[cfg(feature = "capture")]
    #[test]
    fn a_still_scene_shows_the_new_picture_under_the_same_name() {
        use crate::desktop::media::{loom_image_close, loom_image_create, loom_image_push, named_pictures::{loom_host_page_image_source, loom_host_page_registered_image_changed}};
        let _guard = exclusive();
        let [red, blue, green] = [[255, 0, 0, 255], [0, 0, 255, 255], [0, 255, 0, 255_u8]];
        let fill = |id, first: [u8; 4], last: [u8; 4]| assert!(loom_image_push(id, 4, 1, Some([first, first, last, last].concat().as_slice().into())));
        for (options, nodes) in [
            ("", r#"Emitter3D(image: "resource:particles.png", frames: [2, 1], rate: 2, life: 3, velocity: 0, size: 0.5, warmUp: 0.6)"#),
            (", linear: true", r##"Light(.ambient, intensity: 1); Mesh(.plane).size([8, 1, 2]).position([2, 0, 0]).rotation([90, 0, 0]).material(.gloss("#ffffff", texture: ["asset": "resource:particles.png", "filter": "nearest"]))"##),
        ] {
            let [id, other] = [(); 2].map(|()| loom_image_create());
            SHEET.set(Some(id));
            loom_host_page_image_source(Some(sheet));
            let mut shot = PanelShot::open(&format!("Scene3D(camera: .ortho(size: 4, position: [0, 0, 10]), paused: true{options}) {{ {nodes} }}.frame(width: 200, height: 200)"));
            let empty = shot.pixel(100, 100);
            let mut next = || {
                shot.draw(0.);
                let image = shot.pages.pages[0].2.root.scenes.frames.images()[0].pixels.clone();
                (shot.pixel(100, 100), image)
            };
            for (first, last) in [(red, blue), (blue, red)] {
                fill(id, first, last);
                let (seen, drawn) = next();
                assert_eq!(seen, first, "{nodes}");
                loom_host_page_registered_image_changed();
                assert!(Arc::ptr_eq(&drawn, &next().1), "{nodes}");
            }
            SHEET.set(Some(other));
            loom_host_page_registered_image_changed();
            assert_eq!(next().0, blue, "{nodes}");
            fill(other, green, red);
            assert_eq!(next().0, green, "{nodes}");
            SHEET.set(None);
            loom_host_page_registered_image_changed();
            assert_eq!(next().0, empty, "{nodes}");
            loom_host_page_image_source(None);
            [id, other].into_iter().for_each(|id| loom_image_close(id));
        }
    }

    #[cfg(feature = "capture")]
    #[test]
    fn a_page_does_not_wait_for_the_picture_of_a_scene_that_left() {
        use crate::desktop::media::{loom_image_close, loom_image_create, loom_image_push, named_pictures::{loom_host_page_image_source, loom_host_page_registered_image_changed}};
        let _guard = exclusive();
        let [id, other] = [(); 2].map(|()| loom_image_create());
        assert!(loom_image_push(id, 1, 1, Some([255, 0, 0, 255].as_slice().into())));
        SHEET.set(Some(id));
        loom_host_page_image_source(Some(sheet));
        let mut shot = PanelShot::open("state shown = true\non leave() { shown = false }\nZStack { if shown { Scene3D(paused: true) { Emitter3D(image: \"resource:particles.png\", rate: 2, life: 3, warmUp: 0.6) }.frame(width: 200, height: 200) } }");
        let waits = |shot: &PanelShot| shot.pages.pages[0].2.root.scenes.awaits();
        assert!(!waits(&shot));
        SHEET.set(Some(other));
        loom_host_page_registered_image_changed();
        for time in [0.1, 0.2] {
            shot.draw(time);
            assert!(waits(&shot), "{time}");
        }
        shot.send("leave", 0.3);
        shot.draw(0.3);
        shot.draw(0.4);
        assert!(!waits(&shot));
        loom_host_page_image_source(None);
        [id, other].into_iter().for_each(|id| loom_image_close(id));
    }

    #[cfg(feature = "capture")]
    fn in_panel(views: &str, look: &str) -> String {
        format!("Panel3D(.texture, width: 2) {{ {views} }}.frame(width: 100, height: 100){look}")
    }

    #[cfg(feature = "capture")]
    const UNLIT: &str = ".material(.unlit)";

    #[cfg(feature = "capture")]
    const RED: &str = r##"Rect().fill("#ff0000")"##;

    #[cfg(feature = "capture")]
    fn close(value: u8, expected: u8) -> bool {
        value.abs_diff(expected) <= 1
    }

    #[cfg(feature = "capture")]
    #[test]
    fn the_views_of_a_panel_are_in_the_scene() {
        let _guard = exclusive();
        let views = r##"HStack(spacing: 0) { Rect().fill("#ff0000").frame(width: 50, height: 100); VStack(spacing: 0) { Rect().fill("#00ff00").frame(width: 50, height: 50); Rect().fill("#0000ff").frame(width: 50, height: 50) } }"##;
        let shot = PanelShot::open(&in_scene(&in_panel(views, UNLIT)));
        assert_eq!(shot.pixel(75, 100), [255, 0, 0, 255]);
        assert_eq!(shot.pixel(125, 75), [0, 255, 0, 255]);
        assert_eq!(shot.pixel(125, 125), [0, 0, 255, 255]);
        assert_eq!(shot.pixel(20, 100), [0, 0, 0, 255]);
    }

    #[cfg(feature = "capture")]
    #[test]
    fn a_faded_rounded_and_turned_view_of_a_panel_is_drawn_like_in_the_window() {
        let _guard = exclusive();
        let views = r##"ZStack { Rect().fill("#ffffff").frame(width: 100, height: 100); Rect().fill("#ff0000").frame(width: 40, height: 40).rotation(45).opacity(0.5) }"##;
        let shot = PanelShot::open(&in_scene(&in_panel(views, ".cornerRadius(50).clip().material(.unlit)")));
        assert_eq!(shot.pixel(54, 54), [0, 0, 0, 255]);
        let (middle, corner) = (shot.pixel(100, 100), shot.pixel(120, 120));
        assert_eq!(middle[0], 255);
        assert!(close(middle[1], 128), "{middle:?}");
        assert!(close(corner[1], 255), "{corner:?}");
        assert!(close(shot.pixel(124, 100)[1], 128));
    }

    #[cfg(feature = "capture")]
    #[test]
    fn a_view_with_depth_is_a_trapezoid_in_a_panel() {
        let _guard = exclusive();
        let heights = |perspective: u32| {
            let views = format!(r##"{RED}.frame(width: 80, height: 60).rotation3D(45, axis: "y", perspective: {perspective})"##);
            let shot = PanelShot::open(&in_scene(&in_panel(&views, UNLIT)));
            let (width, height, pixels) = shot.scene();
            assert_eq!([width, height], [200, 200]);
            [76, 116].map(|x| (0..height).filter(|y| pixels[(y * width + x) * 4] > 127).count())
        };
        let (flat, deep) = (heights(100_000), heights(120));
        assert!(flat.iter().all(|height| height.abs_diff(60) <= 1), "{flat:?}");
        assert!(deep[0] > deep[1] + 10, "{deep:?}");
    }

    #[cfg(feature = "capture")]
    #[test]
    fn a_panel_is_drawn_again_only_when_its_views_change() {
        let _guard = exclusive();
        let panels = [
            in_panel(r##"Rect().fill(on ? "#00ff00" : "#ff0000")"##, UNLIT),
            in_panel(r##"Rect().fill("#0000ff")"##, ".position([5, 0, 0])"),
        ]
        .join("; ");
        let source = format!(
            "state on = false\nstate other = 0\non resize() {{ other = 5 }}\non light() {{ on = true }}\nVStack {{ {}; Rect().frame(width: other + 1, height: 1) }}",
            in_scene(&panels)
        );
        let mut shot = PanelShot::open(&source);
        assert_eq!(shot.drawings(), 2);
        assert!(!shot.moving());
        shot.draw(1.);
        shot.send("resize", 2.);
        shot.draw(2.);
        assert_eq!(shot.drawings(), 2);
        shot.send("light", 3.);
        shot.draw(3.);
        assert_eq!(shot.drawings(), 3);
        assert_eq!(shot.pixel(100, 90), [0, 255, 0, 255]);
        assert!(!shot.moving());
    }

    #[cfg(feature = "capture")]
    #[test]
    fn a_panel_follows_an_animation_in_its_views_to_the_end() {
        let _guard = exclusive();
        let views = format!("{RED}.frame(width: wide ? 100 : 20, height: 100).animation(.linear(0.2))");
        let source = format!("state wide = false\non widen() {{ wide = true }}\n{}", in_scene(&in_panel(&views, UNLIT)));
        let mut shot = PanelShot::open(&source);
        assert_eq!(shot.pixel(60, 100)[0], 0);
        shot.send("widen", 0.);
        for step in 0..=20 {
            shot.draw(1. + f64::from(step) / 60.);
        }
        assert_eq!(shot.pixel(60, 100)[0], 255);
        let count = shot.drawings();
        assert!(count > 6, "{count}");
        for step in 0..=5 {
            shot.draw(2. + f64::from(step) / 60.);
        }
        assert_eq!(shot.drawings(), count);
    }

    #[cfg(feature = "capture")]
    #[test]
    fn a_slanted_view_in_a_panel_is_drawn_in_its_place() {
        let _guard = exclusive();
        let views = format!("{RED}.frame(width: 40, height: 40).transform(matrix: [1, 0, 1, 1, 0, 0])");
        let shot = PanelShot::open(&in_scene(&in_panel(&views, UNLIT)));
        for (x, y, red) in [(64, 82, 255), (100, 100, 255), (134, 118, 255), (84, 118, 0), (116, 82, 0)] {
            assert_eq!(shot.pixel(x, y)[0], red, "{x} {y}");
        }
    }

    #[cfg(feature = "capture")]
    #[test]
    fn a_still_ascii_scene_repeats_real_glyphs_and_returns_to_plain_pixels() {
        let _guard = exclusive();
        text::install(text::tests::bundled());
        let mut shot = PanelShot::open(r##"
            state effect = true
            on clear() { effect = false }
            ZStack(alignment: .topLeading) {
                Scene3D(camera: .ortho(size: 4, position: [0, 0, 10], target: [0, 0, 0]), paused: true) {
                    Mesh(.box).size([12, 12, 1]).material(.unlit("#ff0000"))
                }.ascii(effect, cell: [12, 16], ramp: "#", edges: false, crisp: true).frame(width: 117, height: 79)
            }.fillWidth().fillHeight()
        "##);
        let (width, height, image) = shot.scene();
        assert_eq!((width, height, image.len()), (117, 79, 117 * 79 * 4));
        assert!(!shot.moving());
        let mut coverage = std::collections::BTreeSet::new();
        for row in image.as_chunks::<4>().0.chunks_exact(width).take(16) {
            for (pixel, next) in row[..12].iter().zip(&row[12..]) {
                assert_eq!(pixel[0], next[0]);
                assert_eq!(pixel[3], 255);
                coverage.insert(pixel[0]);
            }
        }
        assert!(coverage.len() > 2);
        shot.send("clear", 0.05);
        shot.draw(0.05);
        let plain = shot.scene().2;
        assert!(plain != image);
        assert_eq!(&plain[..4], &[255, 0, 0, 255]);
        assert!(!shot.moving());
    }

    #[cfg(feature = "capture")]
    #[test]
    fn a_hidden_scene_gives_back_the_panel_pictures_and_draws_them_again() {
        let _guard = exclusive();
        let source = format!(
            "state shown = true\non hide() {{ shown = false }}\non show() {{ shown = true }}\nVStack {{ {}.hidden(!shown) }}",
            in_scene(&in_panel(RED, UNLIT))
        );
        let mut shot = PanelShot::open(&source);
        assert!(shot.bytes() > 200 * 200 * 4 + 100 * 100 * 4, "{}", shot.bytes());
        shot.send("hide", 1.);
        shot.draw(1.);
        let hidden = shot.pages.scene_frame(shot.page, 0, &mut []).unwrap();
        assert!(hidden[1] < 1000, "{hidden:?}");
        shot.send("show", 2.);
        shot.draw(2.);
        assert_eq!(shot.drawings(), 2);
        assert_eq!(shot.pixel(100, 100), [255, 0, 0, 255]);
    }

    #[cfg(feature = "capture")]
    #[test]
    fn a_panel_that_trades_places_with_another_is_drawn_again() {
        let _guard = exclusive();
        let panels = [
            in_panel(RED, ".visible(first).material(.unlit)"),
            in_panel(r##"Rect().fill("#00ff00")"##, ".visible(!first).material(.unlit)"),
        ]
        .join("; ");
        let source = format!("state first = true\non front() {{ first = true }}\non back() {{ first = false }}\n{}", in_scene(&panels));
        let mut shot = PanelShot::make(&source);
        for (time, first) in [true, false, true].into_iter().enumerate() {
            shot.send(if first { "front" } else { "back" }, time as f64);
            shot.draw(time as f64);
            assert_eq!(shot.pixel(100, 100), if first { [255, 0, 0, 255] } else { [0, 255, 0, 255] }, "{time}");
        }
        assert_eq!(shot.drawings(), 3);
    }

    #[cfg(feature = "capture")]
    #[test]
    fn a_layers_panel_is_drawn_without_light() {
        let _guard = exclusive();
        let button = format!("{RED}.frame(width: 40, height: 40)");
        let layers = PanelShot::open(&in_scene(&format!("Panel3D(width: 2) {{ {button} }}.frame(width: 100, height: 100)")));
        let drawn = layers.pixel(100, 100);
        assert_ne!(drawn, [0, 0, 0, 255]);
        let unlit = PanelShot::open(&in_scene(&in_panel(&button, ".material(.unlit).castShadow(false).receiveShadow(false)")));
        assert_eq!(drawn, unlit.pixel(100, 100));
    }
}
