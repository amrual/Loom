use super::*;
use crate::tree::sway::Air;
use loom_raster_3d::{GrassField, Light};
use std::collections::BTreeMap;
pub type GlyphMask = fn(char, [usize; 2], bool) -> Option<Vec<u8>>;

struct Playback {
    asset: u32,
    spec: Play,
    rig: Option<RigSpec>,
    look_at: Option<u64>,
    steps: Vec<String>,
    player: Option<Box<dyn ModelPlayer>>,
    shapes: Vec<Shape>,
    hidden: Option<Vec<usize>>,
}

#[derive(Clone, Default)]
pub(crate) struct Shape {
    weights: Vec<f32>,
    pub(crate) mesh: Option<loom_raster_3d::Mesh>,
}

impl Playback {
    fn start(&mut self, resources: &std::collections::HashMap<u32, std::sync::Arc<ModelResource>>) -> Option<&mut Box<dyn ModelPlayer>> {
        if self.player.is_none() {
            let mut player = resources.get(&self.asset)?.animation.clone()?.player();
            player.configure(&self.spec);
            player.hold(self.rig.as_ref());
            player.hide(self.hidden.as_deref().unwrap_or_default());
            self.player = Some(player);
            self.shapes.clear();
        }
        self.player.as_mut()
    }

    fn reshape(&mut self, asset: &ModelResource) {
        let Some(player) = self.player.as_ref().filter(|_| !asset.is_part) else { return self.shapes.clear() };
        if self.shapes.len() != asset.parts.len() { self.shapes.clear(); }
        for (i, (&submesh, part)) in asset.submeshes.iter().zip(&asset.parts).enumerate() {
            let weights = player.weights(submesh);
            if weights.is_empty() { continue; }
            if self.shapes.is_empty() { self.shapes.resize(asset.parts.len(), Shape::default()); }
            let shape = &mut self.shapes[i];
            if shape.weights == weights { continue; }
            shape.weights = weights.to_vec();
            let mut vertices = part.mesh.vertices().to_vec();
            shape.mesh = player.reshape(submesh, part.mesh.vertices(), &mut vertices)
                .then(|| part.mesh.reshaped(vertices).ok()).flatten();
        }
    }
}

impl ModelResource {
    fn joint(&self, track: Option<&mut Playback>, name: &str) -> Option<Matrix> {
        let joint = self.outline.joint(name)?;
        let player = track.and_then(|track| track.player.as_mut());
        player.and_then(|player| player.joint(joint)).or_else(|| self.outline.rest(joint))
    }
}

struct Players<'a, P> {
    poses: &'a mut P,
    playing: &'a mut BTreeMap<u64, Playback>,
    resources: &'a std::collections::HashMap<u32, std::sync::Arc<ModelResource>>,
    is_still: bool,
    dust: &'a mut Dust,
    dt: f32,
    time: f64,
    wind: V,
}

impl<P: ModelPoses> ModelPoses for Players<'_, P> {
    fn evaluate(&mut self, dt: f32, models: &[(Id, u32)], changes: &mut Vec<(Id, Bounds)>) {
        self.poses.evaluate(dt, models, changes);
    }

    fn settle(&mut self, scene: &Snapshot<'_>, changes: &mut Vec<(Id, Bounds)>) {
        self.poses.settle(scene, changes);
        for (&key, track) in self.playing.iter_mut() {
            let Some(walker) = scene.authored(key) else { continue };
            let (Some(rig), Some(player)) = (&track.rig, &mut track.player) else { continue };
            let Some(placed) = scene.get(walker).filter(|placed| placed.shown) else { continue };
            let point = rig.look.as_ref().and_then(|look| look.point);
            let seen = || scene.get(scene.authored(track.look_at?)?).map(|placed| xyz(placed.world[3]));
            let frame = NodeFrame {
                position: xyz(placed.world[3]),
                instance: scene.sized(walker).unwrap_or(placed.world),
                is_still: self.is_still,
                dt: self.dt,
                time: self.time as f32,
                wind: self.wind,
                look_target: point.or_else(seen),
            };
            let grounds = tree::ground::Grounds { snapshot: scene, walker };
            let resource = self.resources.get(&track.asset);
            let bounds = player.settle(&frame, &mut |query| grounds.hit(query));
            let is_part = resource.is_some_and(|r| r.is_part);
            changes.extend(bounds.filter(|_| !is_part).map(|bounds| (walker, bounds)));
            let (Some(feet), Some(resource)) = (&rig.feet, resource) else { continue };
            if self.dt == 0. {
                continue;
            }
            for (joint, place) in player.landings() {
                if let Some(color) = feet.dust { self.dust.spawn(place, color, self.time); }
                if feet.events { track.steps.push(resource.joints[joint].clone()); }
            }
        }
    }

    fn joint(&mut self, key: u64, model: u32, name: &str) -> Option<Matrix> {
        self.resources.get(&model)?.joint(self.playing.get_mut(&key), name)
    }
}

pub struct Driver {
    playing: BTreeMap<u64, Playback>,
    resting: BTreeMap<u64, Playback>,
    pub scene: Scene,
    pub(crate) ascii: Option<AsciiStyle>,
    pub(crate) ascii_nodes: std::collections::HashMap<u64, document::AsciiNode>,
    pub(crate) deformables: document::soft_scene::Deformables,
    pub(crate) materials: std::collections::HashMap<u64, document::material::MaterialProgram>,
    pub glyphs_available: bool,
    pub native_surface: bool,
    pub lists: bool,
    pub glyph_mask: Option<GlyphMask>,
    pub(crate) glyphs: Vec<char>,
    pub(crate) grass: document::glyphs::Grass,
    dust: Dust,
    pub(crate) waters: document::glyphs::Waters,
    pub(crate) masked: Vec<char>,
    pub raster_size: Option<[usize; 2]>,
    pub(crate) sprites: std::collections::HashMap<u64, document::shaders::Sprites>,
    pub(crate) clouds: std::collections::HashMap<u64, document::particles::Cloud>,
    heights: Option<Box<loom_terrain_particles::particles::Heights>>,
    trust: Trust,
    pub(crate) resources: std::collections::HashMap<u32, std::sync::Arc<ModelResource>>,
    pub camera: GameCamera,
    pub config: Config,
    pub budget: TickBudget,
    pub pointer: Pointer,
    pub(crate) view: Option<(Projection, [f64; 2])>,
    panels: PagePanels,
    pub navigation: Navigation,
    walks: Vec<Walk>,
    pub phases: Phases,
    pub(crate) picture: crate::raster::Picture,
    pub time: f64,
    pub paused: bool,
    pub ticking: bool,
    pub wind: V,
    pub shadows: bool,
    pub shadow_strength: f32,
    pub shadow_ambient: f32,
    pub(crate) follow_instance: Option<(Option<u64>, V, f32)>,
    last_tick: f64,
    limit: f64,
    is_awake: bool,
    is_stirred: bool,
    is_commanded: bool,
}
pub struct Frame<'a> {
    pub snapshot: Snapshot<'a>,
    pub projection: Projection,
    pub light: &'a Light,
    pub picture: &'a loom_raster_3d::Scene,
    pub ascii: Option<AsciiFrame<'a>>,
    pub tick: Option<f64>,
    pub lively: bool,
    pub reads_time: bool,
    pub panels: &'a [PanelView],
}
pub struct AsciiFrame<'a> {
    pub style: &'a AsciiStyle,
    pub grid: loom_ascii_3d::Grid,
    pub rects: Vec<[f32; 4]>,
    pub level: usize,
    pub fog: u32,
}

impl Driver {
    pub fn programs(&self) -> impl Iterator<Item = &std::sync::Arc<loom_raster_3d::metal::Program>> {
        let materials = self.materials.values().filter_map(document::material::MaterialProgram::program);
        materials.chain(self.sprites.values().filter_map(document::shaders::Sprites::program))
    }

    pub(crate) fn aim(&mut self, find: impl Fn(&str) -> Option<u64>) {
        for track in self.playing.values_mut() {
            let look = track.rig.as_ref().and_then(|rig| rig.look.as_ref());
            track.look_at = look.and_then(|look| find(look.node.as_ref()?));
        }
    }

    pub(crate) fn play(&mut self, key: u64, request: Option<(u32, Play, Option<RigSpec>)>) {
        let Some((asset, spec, rig)) = request else {
            self.resting.remove(&key);
            if self.playing.remove(&key).is_some() { self.picture.changed_material.push(key); }
            return;
        };
        let animation = |asset| self.resources.get(&asset)?.animation.as_ref();
        let is_same_model = |old| old == asset || animation(old).zip(animation(asset)).is_some_and(|(a, b)| std::sync::Arc::ptr_eq(a, b));
        if let Some(current) = self.playing.get_mut(&key).filter(|p| is_same_model(p.asset)) {
            let is_held = current.asset == asset && current.rig == rig;
            current.asset = asset;
            if current.spec != spec {
                current.spec = spec;
                if let Some(player) = &mut current.player { player.configure(&current.spec); }
            }
            if !is_held {
                current.rig = rig;
                if let Some(player) = &mut current.player { player.hold(current.rig.as_ref()); }
            }
        } else {
            let is_resting = spec.clip.is_empty() && spec.layers.is_empty() && rig.is_none();
            let (from, into) = if is_resting { (&mut self.playing, &mut self.resting) } else { (&mut self.resting, &mut self.playing) };
            from.remove(&key);
            into.insert(key, Playback { asset, spec, rig, look_at: None, steps: vec![], player: None, shapes: vec![], hidden: None });
        }
        self.hide(key);
    }

    fn hide(&mut self, key: u64) {
        let Some(track) = self.playing.get_mut(&key).or_else(|| self.resting.get_mut(&key)) else { return };
        let filter = self.picture.filters.get(&key);
        if filter.is_none() && track.hidden.is_none() { return; }
        let Some(asset) = self.resources.get(&track.asset) else { return };
        let (hidden, bounds) = asset.left(|name| filter.is_some_and(|filter| filter.hides(name)));
        self.scene.pose(key, bounds);
        if let Some(player) = &mut track.player { player.hide(&hidden); }
        track.hidden = filter.map(|_| hidden);
    }

    pub(crate) fn command_model(&mut self, key: u64, command: ModelCommand<'_>) -> bool {
        let is_resting = self.resting.contains_key(&key);
        let tracks = if is_resting { &mut self.resting } else { &mut self.playing };
        let player = tracks.get_mut(&key).and_then(|track| track.start(&self.resources));
        let is_done = player.is_some_and(|player| player.command(command));
        self.is_commanded |= is_done;
        if is_resting && is_done { self.playing.extend(self.resting.remove_entry(&key)); }
        is_done
    }

    pub(crate) fn catch_up(&mut self) {
        if !std::mem::take(&mut self.is_commanded) { return; }
        let (playing, resources) = (&mut self.playing, &self.resources);
        self.scene.carry(self.time as f32, |key, model, name| {
            resources.get(&model)?.joint(playing.get_mut(&key), name)
        });
    }

    pub(crate) fn joint(&mut self, key: u64, name: &str) -> Option<V> {
        let track = self.playing.get_mut(&key).or_else(|| self.resting.get_mut(&key))?;
        track.start(&self.resources);
        let joint = xyz(self.resources.get(&track.asset)?.joint(Some(track), name)?[3]);
        let snapshot = self.scene.snapshot();
        snapshot.place(snapshot.authored(key)?, joint)
    }

    pub(crate) fn retain_players(&mut self, keep: impl Fn(&u64) -> bool) {
        self.playing.retain(|k, _| keep(k));
        self.resting.retain(|k, _| keep(k));
    }

    pub(crate) fn take_clip_events(&mut self) -> Vec<(Id, String, String)> {
        let snapshot = self.scene.snapshot();
        let mut events = Vec::new();
        for (&key, track) in &mut self.playing {
            let (Some(id), Some(player)) = (snapshot.authored(key), &mut track.player) else { continue };
            events.extend(player.take_events().into_iter().map(|(name, clip)| (id, name, clip)));
            if !track.steps.is_empty() {
                events.extend(track.steps.drain(..).map(|foot| (id, "footstep".into(), foot)));
            }
        }
        events.sort_by_key(|event| event.0.index);
        events.truncate(16);
        events
    }

    pub const MAX_SCENES: usize = 4;
    pub fn trust(&self) -> Trust {
        self.trust
    }

    pub fn rate(&self, is_used: bool, has_ticks: bool) -> f64 {
        let idle = self.config.effective(60.).idle_fps;
        if is_used || idle <= 0. && (has_ticks && self.ticking || self.is_awake || !self.camera.settled) {
            120.
        } else if idle > 0. {
            idle
        } else {
            60.
        }
    }

    pub fn new(trust: Trust) -> Self {
        Self {
            playing: Default::default(),
            resting: Default::default(),
            deformables: Default::default(),
            materials: Default::default(),
            sprites: Default::default(),
            ascii: None,
            ascii_nodes: Default::default(),
            glyphs_available: true,
            native_surface: false,
            lists: false,
            glyph_mask: None,
            glyphs: Vec::new(),
            grass: Default::default(),
            dust: Default::default(),
            waters: Default::default(),
            masked: Vec::new(),
            raster_size: None,
            clouds: Default::default(),
            heights: None,
            scene: Scene::new(trust),
            trust,
            resources: Default::default(),
            camera: GameCamera::default(),
            config: Config::default(),
            budget: TickBudget::new(trust, f64::NAN),
            pointer: Pointer::default(),
            view: None,
            panels: PagePanels::new(trust),
            navigation: Navigation::default(),
            walks: Vec::new(),
            phases: Phases::default(),
            picture: crate::raster::Picture::new(trust),
            time: 0.,
            paused: false,
            ticking: true,
            wind: [0.; 3],
            shadows: true,
            shadow_strength: 0.65,
            shadow_ambient: 1.,
            follow_instance: None,
            last_tick: 0.,
            limit: trust.limits().ticks as f64,
            is_awake: false,
            is_stirred: false,
            is_commanded: false,
        }
    }
    pub fn material_textures(&mut self) -> impl Iterator<Item = (
        &[Option<loom_runtime::display::ShaderTexture>; 2],
        &mut Option<crate::FillPictures>,
    )> {
        let snapshot = self.scene.snapshot();
        self.materials
            .iter_mut()
            .filter_map(move |(&key, program)| {
                let inputs = program
                    .inputs
                    .as_mut()
                    .filter(|inputs| inputs.reads_pictures)?;
                let placed = snapshot.authored(key).and_then(|id| snapshot.get(id));
                if !placed.is_some_and(|node| node.shown) {
                    inputs.pictures = None;
                    return None;
                }
                Some((&inputs.textures, &mut inputs.pictures))
            })
    }

    pub fn texture(&mut self, name: &str, texture: Option<&loom_raster_3d::Texture>) {
        self.picture.texture(name, texture)
    }
    pub fn model_asset(
        &mut self,
        id: u32,
        asset: Option<ModelAsset<'_>>,
    ) -> Result<(), loom_raster_3d::Error> {
        let resource = asset
            .map(|a| ModelResource::prepare(a, self.trust))
            .transpose()?;
        self.model_resource(id, resource)
    }
    pub fn model_resource(
        &mut self,
        id: u32,
        resource: Option<std::sync::Arc<ModelResource>>,
    ) -> Result<(), loom_raster_3d::Error> {
        if resource.as_ref().is_some_and(|r| r.trust != self.trust) {
            return Err(loom_raster_3d::Error::Limit);
        }
        if let (Some(current), Some(new)) = (self.resources.get(&id), resource.as_ref()) {
            if std::sync::Arc::ptr_eq(current, new) {
                return Ok(());
            }
        }
        for track in self.playing.values_mut().chain(self.resting.values_mut()).filter(|track| track.asset == id) {
            track.player = None;
        }
        self.picture.model(id, resource.as_deref());
        self.scene
            .install_bounds(id, resource.as_ref().and_then(|r| r.bounds));
        if let Some(r) = resource {
            self.resources.insert(id, r);
            let users: Vec<_> = self.playing.iter().chain(&self.resting).filter(|(_, track)| track.asset == id).map(|(&key, _)| key).collect();
            for key in users { self.hide(key); }
        } else {
            self.resources.remove(&id);
        }
        Ok(())
    }
    pub fn mesh(&mut self, id: u32, asset: Option<&loom_raster_3d::Mesh>) -> bool {
        self.picture.mesh(id, asset)
    }
    pub fn listener(&self) -> Option<([V; 3], bool)> {
        let (projection, _) = self.view?;
        let eye = self.picture.scene.view.eye;
        let forward = cross(projection.up, projection.right);
        let up = if forward[1].abs() > 0.999 { [0., 0., -1.] } else { [0., 1., 0.] };
        let axes = [eye, forward, up];
        axes.iter().flatten().all(|v| v.is_finite()).then_some((axes, self.paused))
    }

    pub fn sound_position(&self, identity: u64) -> Option<V> {
        let snapshot = self.scene.snapshot();
        let point = xyz(snapshot.get(snapshot.authored(identity)?)?.world[3]);
        point.iter().all(|v| v.is_finite()).then_some(point)
    }

    pub fn fixed_navigation(&mut self, h: f32, physics: &mut impl Physics) {
        self.walks.clear();
        self.navigation
            .step(h, physics.characters(), &mut self.walks);
        if !self.walks.is_empty() {
            physics.walk(&self.walks);
        }
    }

    pub(crate) fn placed_panels(&self) -> &[PanelView] {
        &self.panels.views
    }

    pub fn panel_pictures(&mut self, pictures: &[(Id, Option<&loom_raster_3d::Texture>)]) {
        for &(id, picture) in pictures {
            if self.scene.is_panel(id) {
                self.panels.install(id, picture);
            }
        }
    }
    pub fn frame(
        &mut self,
        elapsed: f64,
        size: [f32; 2],
        commands: &[Command],
        physics: &mut impl Physics,
        poses: &mut impl ModelPoses,
    ) -> Frame<'_> {
        self.frame_layout(None, elapsed, size, commands, physics, poses)
    }
    pub(crate) fn frame_layout(
        &mut self,
        layout: Option<&loom_runtime::layout::page::PageLayout>,
        elapsed: f64,
        size: [f32; 2],
        commands: &[Command],
        physics: &mut impl Physics,
        poses: &mut impl ModelPoses,
    ) -> Frame<'_> {
        let step = if self.paused || !elapsed.is_finite() {
            0.
        } else {
            elapsed.clamp(0., 0.1)
        };
        self.walks.clear();
        for command in commands {
            if let Command::Game(game) = *command {
                match game {
                    GameCommand::Shake(amount) => self.camera.shake(amount),
                    GameCommand::SetCamera(camera) => self.camera.override_view = camera,
                    GameCommand::Navigate {
                        body,
                        target,
                        speed,
                    } => {
                        self.scene.update_navigation(&mut self.navigation);
                        if let Some((_, from)) = physics.characters().iter().find(|c| c.0 == body) {
                            if let Some(walk) = self.navigation.navigate(body, *from, target, speed)
                            {
                                self.walks.push(walk);
                            }
                        }
                    }
                }
            }
        }
        if !self.walks.is_empty() {
            physics.walk(&self.walks);
        }
        self.time += step;
        if step > 0. {
            let planes: &[V4] = self.view.as_ref().map_or(&[], |(view, _)| &view.planes);
            let air = Air { wind: self.wind, gust: self.phases.gust as f32, planes };
            self.is_stirred = self.scene.sway(self.time as f32, step as f32, &air);
        }
        self.is_stirred |= !commands.is_empty() && !self.scene.sways().is_empty();
        for (&key, track) in &mut self.playing {
            let is_part = self.resources.get(&track.asset).is_some_and(|r| r.is_part);
            let bounds = track.start(&self.resources).and_then(|player| player.advance(step as f32));
            if let Some(bounds) = bounds.filter(|_| !is_part) { self.scene.pose(key, Some(bounds)); }
        }
        self.is_commanded = false;
        self.scene.redraw_lands(&mut self.picture);
        let swings = self.scene.sways().speeds();
        let mut poses = Players {
            poses,
            playing: &mut self.playing,
            resources: &self.resources,
            is_still: step == 0. && commands.is_empty(),
            dust: &mut self.dust,
            dt: step as f32,
            time: self.time,
            wind: self.wind,
        };
        let snapshot = self.scene.evaluate(self.time, step as f32, commands, physics, &mut poses);
        let animating = self.playing.iter().any(|(&key, track)| {
            let is_shown = || snapshot.get(snapshot.authored(key)?).map(|placed| placed.shown);
            track.player.as_ref().is_some_and(|player| player.moving() || player.settling() && is_shown() == Some(true))
        });
        self.is_awake = snapshot.is_awake();
        let c = self.config.effective(60.);
        if let Some((key, offset, smoothing)) = self.follow_instance {
            let id = key.and_then(|k| snapshot.authored(k)).unwrap_or(Id {
                index: u32::MAX,
                generation: 0,
            });
            self.camera.follow = Some(Follow {
                id,
                offset,
                smoothing,
            });
        }
        let camera = self.camera.look(&snapshot, step, None);
        let projection = camera.project(size);
        self.view = Some((projection, size.map(f64::from)));
        self.phases
            .advance(self.time, self.wind, c.gust, c.atmosphere.velocity);
        if self.picture.scene.view.linear != c.linear {
            self.picture.changed_material.extend(self.picture.gloss.keys().chain(self.picture.colors.keys()).chain(&self.picture.terrain).copied());
            self.picture.scene.view.linear = c.linear;
        }
        self.picture.lettering.settle(&mut self.picture.scene.detail.glyphs, &mut self.picture.changed_material);
        self.picture.lettering.go(&snapshot, step as f32, |key| {
            let is_playing = self.playing.get(&key).and_then(|track| track.player.as_ref()).is_some_and(|player| player.moving());
            f32::from(u8::from(is_playing)) + swings.iter().find(|swing| swing.0 == key).map_or(0., |swing| swing.1 * 2.)
        }, &mut self.picture.changed_material);
        let pictures_slide = self.picture.slide(&snapshot, self.time) && !self.paused;
        self.picture.sync(&snapshot);
        for (&key, track) in &mut self.playing {
            let Some(id) = snapshot.authored(key) else { continue };
            let Some(asset) = self.resources.get(&track.asset) else { continue };
            track.reshape(asset);
            if let Some(skin) = track.player.as_ref().and_then(|p| p.skin()) {
                self.picture.pose(key, id.index as usize, asset, skin, &track.shapes);
            }
        }
        let deforming = self.deformables.paint(&snapshot, &mut self.picture, self.trust, step);
        let sprites_active = self.picture.animating_sprites(&snapshot);
        self.picture.scene.view.light.contacts.clear();
        if c.contacts {
            let rigs = self.resources.iter().filter(|(_, r)| !r.joints.is_empty());
            let rigs = rigs.filter_map(|(&id, r)| Some((id, r.clip_bounds?)));
            self.picture.touch_ground(&snapshot, rigs, camera.target);
        }
        let picture = &mut self.picture.scene;
        let view = &mut picture.view;
        view.eye = camera.position;
        view.view_proj = projection.matrix;
        view.right = projection.right;
        view.up = projection.up;
        view.background = c.background;
        view.ascii = c.ascii && self.glyphs_available;
        view.vignette = c.vignette;
        view.clouds_moving = self.phases.moving;
        picture.detail.phases = loom_raster_3d::Phases {
            gust: self.phases.gust,
            wind: self.phases.wind,
            gust_turns: self.phases.turns,
            sway: self.phases.sway,
            direction: self.phases.direction,
        };
        picture.detail.frost = c.frost;
        picture.detail.wetness = c.wetness;
        let active = snapshot.lighting(&mut view.light, c.linear);
        c.atmosphere.configure(&mut view.light, &self.phases);
        view.light.strength = self.shadow_strength;
        view.light.shadow_ambient = self.shadow_ambient;
        view.light.fog = c.fog;
        view.light.fog_color = rgb(c.fog_color.unwrap_or(c.background));
        view.light.projection = (active && self.shadows)
            .then(|| projection.shadow(view.light.towards_sun.map(|x| -x), c.fog.map(|f| f[1])));
        let interval = [self.limit, c.tick_fps]
            .into_iter()
            .filter(|v| *v > 0.)
            .reduce(f64::min)
            .map_or(0., |r| 1. / r * 0.999);
        let elapsed = self.time - self.last_tick;
        let tick = if !self.paused && self.ticking && elapsed >= interval {
            self.last_tick = self.time;
            Some((elapsed.min(0.25) * 10000.).round() / 10000.)
        } else {
            None
        };
        self.grass.draw(&snapshot, &mut picture.detail);
        let puffs: Vec<_> = self.dust.cards(self.time).collect();
        let is_dusty = !puffs.is_empty();
        if is_dusty {
            picture.detail.grass.push(GrassField { blades: puffs, sway: 0., receives: false, is_dust: true, ..GrassField::default() });
        }
        if !self.materials.is_empty() {
            let viewport = self
                .raster_size
                .unwrap_or_else(|| size.map(|v| (v as usize).clamp(1, 1024)));
            for (item, slot) in picture.instances.iter_mut().zip(&self.picture.slots) {
                let Some(key) = snapshot.at(*slot).and_then(|(id, _)| snapshot.key(id)) else {
                    continue;
                };
                if let Some(program) = self.materials.get(&key) {
                    let surface = &mut item.surface;
                    (surface.shader, surface.paint) = if self.lists {
                        (None, program.paint(&picture.view, viewport, size, self.time))
                    } else {
                        (program.prepare(item.transform, &picture.view, viewport, size, self.time), None)
                    };
                }
            }
        }
        let mut sprites_slide = false;
        for layer in self.sprites.values_mut() {
            sprites_slide |= layer.step(self.time);
        }
        document::shaders::draw(&self.sprites, &snapshot, picture, size, self.raster_size, self.lists);
        let particles_active = document::particles::draw(
            &self.clouds,
            &mut self.heights,
            &snapshot,
            &mut self.picture,
            camera.target,
            self.trust,
            self.wind.map(|v| v * self.phases.gust as f32),
        );
        let picture = &mut self.picture.scene;
        let rain = document::particles::rain(&self.clouds, &snapshot);
        self.waters.draw(&snapshot, rain, &mut picture.detail.water);
        if let Some(mask) = self.glyph_mask {
            document::particles::masks(&mut picture.detail, &self.glyphs, &mut self.masked, mask);
        }
        let ascii_moves = picture.view.ascii && self.ascii.as_ref().is_some_and(|style| {
            style.config.animates_without_nodes()
                || (style.config.animate && self.ascii_nodes.values().any(|n| matches!(n.style, 1 | 2)))
        });
        let animated_letters = !picture.view.linear && !picture.view.ascii && self.picture.lettering.moves(&snapshot);
        let lively = animating
            || self.is_stirred
            || animated_letters
            || ascii_moves
            || deforming
            || particles_active
            || is_dusty
            || snapshot.moving
            || snapshot.tweening
            || !self.camera.settled
            || sprites_active && !picture.view.ascii
            || pictures_slide
            || sprites_slide;
        let detail = &picture.detail;
        let reads_time = picture.view.light.clouds.is_some()
            || !detail.grass.is_empty()
            || !detail.particles.is_empty()
            || !detail.emitters.is_empty()
            || !self.sprites.is_empty()
            || pictures_slide
            || animated_letters
            || self.materials.values().any(|program| program.reads_time());
        self.panels.compose(&snapshot, size, layout, picture);
        let ascii = self.ascii.as_ref().filter(|_| picture.view.ascii).and_then(|style| {
            let target = self.raster_size?;
            let scale = (target[0] as f32 / size[0]).min(target[1] as f32 / size[1]);
            let shadow = if picture.shadow().is_some() { 4 << 20 } else { 0 };
            let available = self.trust.limits().texture_bytes.checked_sub(shadow)?;
            let frame = target[0].checked_mul(target[1])?.checked_mul(4)?;
            let grid = if self.native_surface {
                let budget = available.saturating_sub(frame.checked_mul(3)?).max(1 << 20);
                loom_ascii_3d::Grid::surface(target, scale, &style.config, budget, 14)?
            } else {
                loom_ascii_3d::Grid::desktop(target, scale, &style.config, available.checked_sub(frame)?)?
            };
            let camera = picture.view.view_proj;
            picture.view.view_proj = multiply(grid.projection(target), camera);
            picture.ascii_sets = Default::default();
            let mut rects = Vec::new();
            let mut level = 2;
            for (item, slot) in picture.instances.iter_mut().zip(&self.picture.slots) {
                let surface = &mut item.surface;
                surface.ascii_style = 0;
                surface.ascii_set = 0;
                if self.ascii_nodes.is_empty() {
                    continue;
                }
                let Some((id, placed)) = snapshot.at(*slot) else { continue };
                let Some(node) = snapshot.key(id).and_then(|key| self.ascii_nodes.get(&key)) else { continue };
                surface.ascii_style = node.style;
                surface.ascii_set = picture.ascii_sets.index_node(node.settings, node.tint);
                if node.style >= 6 && rects.len() < 32 && placed.shown
                    && let Some(bounds) = placed.bounds
                    && let Some(rect) = loom_ascii_3d::Grid::detail_rect(&camera, bounds.lo, bounds.hi)
                {
                    rects.push(rect);
                    level = level.max(node.settings[3] as usize);
                }
            }
            for (card, &id) in picture.detail.panels.iter_mut().zip(&self.panels.shown) {
                if let Some(node) = snapshot.key(id).and_then(|key| self.ascii_nodes.get(&key)) {
                    card.ascii_style = node.style;
                    card.ascii_set = picture.ascii_sets.index_node(node.settings, node.tint);
                }
            }
            for (field, key) in picture.detail.grass.iter_mut().zip(self.grass.shown()) {
                let node = self.ascii_nodes.get(key);
                field.ascii_style = node.map_or(0, |node| node.style);
                field.ascii_set = node.map_or(0, |node| picture.ascii_sets.index_node(node.settings, node.tint));
            }
            Some(AsciiFrame { style, grid, rects, level, fog: c.fog_color.unwrap_or(c.background) })
        });
        Frame {
            ascii,
            panels: &self.panels.views,
            snapshot,
            light: &picture.view.light,
            picture,
            projection,
            tick,
            lively,
            reads_time,
        }
    }
}
