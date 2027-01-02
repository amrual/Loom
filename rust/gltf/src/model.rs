use super::texture::{Mapping, Textures};
use super::{
    json::Value,
    math::*,
    scene::{sanitize, scalar, vector},
    *,
};
use loom_model_payload::Surface;

struct Material {
    name: String,
    color: V4,
    metal: f32,
    rough: f32,
    lighting: u32,
    double_sided: bool,
    surface: Surface,
    normal: i32,
    scale: f32,
    finish: i32,
    texture: i32,
    mapping: Option<Mapping>,
    optional_uv: bool,
    lost_metal_map: bool,
}
impl Default for Material {
    fn default() -> Self {
        Self {
            name: String::new(),
            texture: -1,
            normal: -1,
            scale: 1.,
            finish: -1,
            mapping: None,
            optional_uv: false,
            lost_metal_map: false,
            color: [1.; 4],
            metal: 1.,
            rough: 1.,
            lighting: 1,
            double_sided: false,
            surface: Surface::default(),
        }
    }
}
fn material(
    o: &Object<'_>,
    i: usize,
    options: Options,
    textures: &mut Textures,
    store: &Store,
    resolve: Option<ResourceSource<'_>>,
) -> Result<Material> {
    let mut m = Material::default();
    if let Some(pbr) = o.object("pbrMetallicRoughness") {
        if let Some(v) = pbr.get("baseColorFactor") {
            let [r, g, b, a] = vector(v)
                .ok_or_else(|| Malformed(format!("material {i} baseColorFactor is invalid")))?;
            m.color = [srgb(r), srgb(g), srgb(b), a.clamp(0., 1.)]
        }
        let amount = |key: &str| {
            pbr.get(key)
                .and_then(Value::number)
                .unwrap_or(1.)
                .clamp(0., 1.) as f32
        };
        m.metal = amount("metallicFactor");
        m.rough = amount("roughnessFactor");
        if let Some(v) = pbr.get("baseColorTexture") {
            let what = format!("material {i} baseColorTexture");
            let info = v
                .object()
                .ok_or_else(|| Malformed(format!("{what} is invalid")))?;
            let ti = info.required("index", textures.entries.len(), &what)?;
            m.mapping = Mapping::read(info, &what)?;
            m.texture = textures.load(
                ti,
                store,
                resolve,
                o.string("alphaMode").unwrap_or("OPAQUE") != "OPAQUE",
            )?;
            if m.texture >= 0 {
                m.surface.wrap = textures.wrap(ti)
            }
        }
    }
    let ext = o.object("extensions");
    if ext.is_some_and(|e| e.contains_key("KHR_materials_unlit")) {
        m.lighting = 4
    }
    m.name = sanitize(o.string("name"), "", options.limits.name_bytes);
    m.double_sided = o.boolean("doubleSided").unwrap_or(false);
    match o.string("alphaMode") {
        Some("MASK") => {
            m.surface.coverage = 1;
            let cutoff = o.get("alphaCutoff").and_then(Value::number).unwrap_or(0.5);
            if cutoff > 1. {
                m.color[3] = 0.;
            }
            m.surface.cutoff = cutoff.clamp(0., 1.) as f32;
        }
        Some("BLEND") => m.surface.coverage = 2,
        _ => {}
    }
    Ok(m)
}

fn emission(
    m: &mut Material,
    o: &Object<'_>,
    i: usize,
    textures: &mut Textures,
    store: &Store,
    resolve: Option<ResourceSource<'_>>,
) {
    let ext = o.object("extensions");
    if m.lighting != 4
        && let Some(factor) = o.get("emissiveFactor").and_then(vector::<3>)
        && factor.iter().any(|v| *v > 0.)
    {
        let strength = ext
            .and_then(|e| e.object("KHR_materials_emissive_strength"))
            .and_then(|e| e.get("emissiveStrength"))
            .and_then(Value::number)
            .unwrap_or(1.)
            .clamp(0., 1e6) as f32;
        if strength == 0. {
            return;
        }
        if let Some(raw) = o.get("emissiveTexture") {
            let Some(info) = raw.object() else { return };
            let Some(ti) = info.index("index").filter(|&i| i < textures.entries.len()) else {
                return;
            };
            let Ok(mapping) = Mapping::read(info, &format!("material {i} emissiveTexture")) else {
                return;
            };
            let mapping = mapping.unwrap_or_default();
            if m.texture < 0 {
                if !textures.provides(i, &mapping.key) {
                    return;
                }
            } else if m.mapping.clone().unwrap_or_default() != mapping {
                return;
            }
            let Ok(id) = textures.load(ti, store, resolve, false) else {
                return;
            };
            if id < 0 {
                return;
            }
            if m.texture < 0 {
                m.mapping = Some(mapping);
                m.optional_uv = true
            }
            m.surface.emission_texture = id;
            m.surface.emission_wrap = textures.wrap(ti);
        }
        m.surface.emission = factor.map(|v| srgb(v * strength))
    }
}

fn average(
    m: &mut Material,
    o: &Object<'_>,
    textures: &mut Textures,
    store: &Store,
    resolve: Option<ResourceSource<'_>>,
) -> Result<()> {
    if let Some(ti) = o
        .object("pbrMetallicRoughness")
        .and_then(|p| p.object("metallicRoughnessTexture"))
        .and_then(|info| info.index("index"))
        && let Some((rough, metal)) = textures.average(ti, store, resolve)?
    {
        m.rough *= rough;
        m.metal *= metal;
    }
    Ok(())
}
fn maps(
    m: &mut Material,
    o: &Object<'_>,
    i: usize,
    textures: &mut Textures,
    store: &Store,
    resolve: Option<ResourceSource<'_>>,
) -> Result<()> {
    if m.lighting != 4 {
        let mut wrap = (m.texture >= 0).then_some(m.surface.wrap);
        let mut select =
            |info: Option<&Object<'_>>, name: &str, tex: &mut Textures| -> Option<usize> {
                let info = info?;
                let ti = info.index("index").filter(|&j| j < tex.entries.len())?;
                let own = Mapping::read(info, &format!("material {i} {name}"))
                    .ok()?
                    .unwrap_or_default();
                if !tex.provides(i, &own.key) {
                    return None;
                }
                let first = m.texture < 0 && !m.optional_uv;
                let w = tex.wrap(ti);
                if (!first && own != m.mapping.clone().unwrap_or_default())
                    || wrap.is_some_and(|n| n != w)
                {
                    return None;
                }
                wrap = Some(w);
                if first {
                    m.mapping = Some(own);
                    m.optional_uv = true
                }
                Some(ti)
            };
        let normals = o.object("normalTexture");
        if let Some(ti) = select(normals, "normalTexture", textures) {
            m.normal = textures.load(ti, store, resolve, false)?;
            m.scale = normals
                .and_then(|n| n.get("scale"))
                .and_then(Value::number)
                .unwrap_or(1.) as f32;
            if !m.scale.is_finite() {
                m.normal = -1
            }
        }
        let gloss = select(
            o.object("pbrMetallicRoughness")
                .and_then(|p| p.object("metallicRoughnessTexture")),
            "metallicRoughnessTexture",
            textures,
        );
        let ao = o.object("occlusionTexture");
        let shade = select(ao, "occlusionTexture", textures);
        let strength = ao
            .and_then(|a| a.get("strength"))
            .and_then(Value::number)
            .unwrap_or(1.)
            .clamp(0., 1.) as f32;
        m.finish = textures.finish(
            shade.filter(|_| strength > 0.),
            strength,
            gloss,
            store,
            resolve,
        )?;
        if let Some(w) = wrap
            && (m.normal >= 0 || m.finish >= 0)
        {
            m.surface.wrap = w
        }
        if m.finish >= 0 && gloss.is_some() {
            return Ok(());
        }
    }
    m.lost_metal_map = m.metal > 0.
        && o.object("pbrMetallicRoughness")
            .is_some_and(|p| p.contains_key("metallicRoughnessTexture"));
    average(m, o, textures, store, resolve)
}
fn transmission(
    m: &mut Material,
    o: &Object<'_>,
    textures: &mut Textures,
    builder: &mut Builder,
    users: &[(usize, &Object<'_>)],
    meshes: &[Mesh],
    resolve: Option<ResourceSource<'_>>,
) -> Option<Vec<(usize, Vec<f32>)>> {
    let ext = o.object("extensions")?;
    let glass = ext.object("KHR_materials_transmission")?;
    if m.lighting == 4
        || m.lost_metal_map
        || m.surface.coverage == 1
        || ext.contains_key("KHR_materials_pbrSpecularGlossiness")
    {
        return None;
    }
    let factor = glass.get("transmissionFactor")?.number()?;
    if !(0.0..=1.0).contains(&factor) || factor == 0. {
        return None;
    }
    let first = m.texture < 0 && m.normal < 0 && m.finish < 0 && m.surface.emission_texture < 0;
    let mut changes = Vec::new();
    let image = if let Some(raw) = glass.get("transmissionTexture") {
        let info = raw.object()?;
        let ti = info.index("index")?;
        let mapping = Mapping::read(info, "transmissionTexture")
            .ok()?
            .unwrap_or_default();
        if !first && mapping != m.mapping.clone().unwrap_or_default() {
            return None;
        }
        let wrap = textures.wrap(ti);
        if (m.texture >= 0 || m.normal >= 0 || m.finish >= 0) && m.surface.wrap != wrap {
            return None;
        }
        let remap = first && mapping != m.mapping.clone().unwrap_or_default();
        for &(index, attrs) in users {
            let mesh = &meshes[index];
            if remap {
                let count = mesh.positions.len() / 3;
                let values = builder
                    .uvs(attrs, Some(&mapping), count, "transmissionTexture")
                    .ok()?;
                changes.push((index, values));
            } else if mesh.uvs.is_empty() {
                return None;
            }
        }
        Some((ti, wrap))
    } else {
        None
    };
    let reflectance = 0.04;
    let [red, green, blue, _] = m.color;
    let tint = (red + green + blue) / 3.;
    let amount = (1. - reflectance) * factor as f32 * tint;
    let coverage = if m.surface.coverage == 0 {
        1.
    } else {
        m.color[3]
    };
    let finish = if m.metal == 0. { -1 } else { m.finish };
    if finish < 0 && m.metal == 1. {
        return None;
    }
    if image.is_some() || finish >= 0 {
        m.texture = textures.glass(
            m.texture,
            finish,
            image.map(|(ti, _)| ti),
            amount,
            m.metal,
            &builder.store,
            resolve,
        )?;
        if let Some((_, wrap)) = image {
            m.surface.wrap = wrap;
        }
        m.color[3] = coverage;
    } else {
        m.color[3] = coverage * (1. - amount * (1. - m.metal));
    }
    m.surface.coverage = 2;
    Some(changes)
}
fn colors(values: &[f32], count: usize, sixteen_bit: bool) -> Vec<u8> {
    if !values.iter().any(|n| *n < 1.) {
        return Vec::new();
    }
    static TABLE: std::sync::OnceLock<[u8; 256]> = std::sync::OnceLock::new();
    let table =
        TABLE.get_or_init(|| std::array::from_fn(|i| (srgb(i as f32 / 255.) * 255. + 0.5) as u8));
    let wide: Option<Vec<u8>> = (sixteen_bit && values.len() >= 1 << 16).then(|| {
        (0..=65535u32)
            .map(|n| (srgb(n as f32 / 65535.) * 255. + 0.5) as u8)
            .collect()
    });
    let channel = |v: f32| {
        let level = v.clamp(0., 1.) * 255.;
        let whole = (level + 0.5) as u8;
        if (level - whole as f32).abs() < 1e-3 {
            table[usize::from(whole)]
        } else if let Some(wide) = &wide {
            wide[usize::from((v * 65535. + 0.5) as u16)]
        } else {
            (srgb(v) * 255. + 0.5) as u8
        }
    };
    let mut out = Vec::with_capacity(count * 4);
    if values.len() == count * 4 {
        for &[r, g, b, a] in values.as_chunks::<4>().0 {
            let alpha = (a.clamp(0., 1.) * 255. + 0.5) as u8;
            out.extend([channel(r), channel(g), channel(b), alpha]);
        }
    } else {
        for &[r, g, b] in values.as_chunks::<3>().0 {
            out.extend([channel(r), channel(g), channel(b), 255]);
        }
    }
    out
}
#[derive(Clone)]
struct Mesh {
    name: String,
    positions: Vec<f32>,
    normals: Vec<f32>,
    uvs: Vec<f32>,
    cards: Vec<f32>,
    colors: Vec<u8>,
    indices: Vec<u32>,
    weights: skin::Weights,
    targets: morph::Targets,
    material: Option<usize>,
}
impl Mesh {
    fn bake(&mut self, m: &Matrix, what: &str) -> Result<()> {
        self.targets.bake(m, &self.normals);
        bake(
            m,
            &mut self.positions,
            &mut self.normals,
            &mut self.cards,
            &mut self.indices,
        );
        self.check_positions(what)
    }
    fn floats(&mut self) -> impl Iterator<Item = &mut Vec<f32>> {
        let columns = [&mut self.positions, &mut self.uvs, &mut self.cards];
        let deltas = self.targets.deltas.iter_mut().flatten();
        let weights = std::iter::once(&mut self.weights.values);
        columns.into_iter().chain(weights).chain(deltas)
    }
    fn row_bytes(&mut self) -> usize {
        let count = self.positions.len() / 3;
        let floats = self.floats().map(|v| v.len()).sum::<usize>();
        (floats * 4 + self.weights.joints.len() * 2 + self.colors.len()) / count
    }
    fn faces(&self) -> Option<Faces> {
        let places = self.positions.as_chunks::<3>().0;
        let mut indices = self.indices.clone();
        let mut repeated = Vec::new();
        let mut facing = vec![None; places.len()];
        for face in indices.as_chunks_mut::<3>().0 {
            let [a, b, c] = face.map(|i| places[i as usize].map(f64::from));
            let [ab, ac] = [b, c].map(|v| std::array::from_fn(|i| v[i] - a[i]));
            let normal = cross64(ab, ac);
            let length = dot64(normal, normal).sqrt();
            if length == 0. {
                continue;
            }
            let normal = normal.map(|v| v / length);
            for i in face {
                let first = *facing[*i as usize].get_or_insert(normal);
                if dot64(first, normal) < 0.9999 {
                    repeated.push(*i);
                    *i = (places.len() + repeated.len()) as u32 - 1
                }
            }
        }
        (!repeated.is_empty()).then_some(Faces { indices, repeated })
    }
    fn split(&mut self, faces: Faces) {
        let count = self.positions.len() / 3;
        for values in self.floats() {
            repeat(values, count, &faces.repeated)
        }
        repeat(&mut self.weights.joints, count, &faces.repeated);
        repeat(&mut self.colors, count, &faces.repeated);
        self.indices = faces.indices
    }
    fn check_positions(&self, what: &str) -> Result<()> {
        if self
            .positions
            .iter()
            .map(|v| v.abs().to_bits())
            .max()
            .unwrap_or(0)
            <= 1e9f32.to_bits()
        {
            return Ok(());
        }
        for v in &self.positions {
            if !v.is_finite() {
                return Err(Malformed(format!("{what} positions are not finite")));
            }
            if v.abs() > 1e9 {
                return Err(LimitExceeded(format!("{what} positions are beyond ±1e+09")));
            }
        }
        Ok(())
    }
}
struct Faces {
    indices: Vec<u32>,
    repeated: Vec<u32>,
}
fn repeat<T: Copy>(values: &mut Vec<T>, count: usize, rows: &[u32]) {
    let width = values.len() / count;
    values.reserve_exact(rows.len() * width);
    for &row in rows {
        let start = row as usize * width;
        values.extend_from_within(start..start + width)
    }
}
struct Builder<'a, 'b> {
    scene: &'b Scene,
    morphed: &'b [bool],
    room: usize,
    skeleton: &'b skin::Skeleton,
    store: Store<'a>,
    options: Options,
    vertices: usize,
    triangles: usize,
    materials: usize,
    mappings: Vec<(Option<Mapping>, bool)>,
}
impl Builder<'_, '_> {
    fn attribute(
        &mut self,
        attrs: &Object<'_>,
        key: &str,
        shape: &str,
        count: usize,
        what: &str,
    ) -> Result<Vec<f32>> {
        let Some(i) = attrs.optional(key, self.store.accessors().len(), what)? else {
            return Ok(Vec::new());
        };
        let a = self.store.accessors()[i];
        if a.count() != count {
            return Err(Malformed(format!(
                "{what} {key} count differs from POSITION"
            )));
        }
        if key.starts_with("TEXCOORD_")
            && (a.component == 5125 || a.component == 5126 && a.normalized)
        {
            return Err(Malformed(format!("{what} {key} component type is invalid")));
        }
        self.store.editable(i, &[shape], &format!("{what} {key}"))
    }
    fn uvs(
        &mut self,
        attrs: &Object<'_>,
        mapping: Option<&Mapping>,
        vc: usize,
        what: &str,
    ) -> Result<Vec<f32>> {
        let key = mapping.map_or("TEXCOORD_0", |m| m.key.as_str());
        let mut uvs = self.attribute(attrs, key, "VEC2", vc, what)?;
        if uvs.is_empty() && mapping.is_some() {
            return Err(Malformed(format!("{what} is missing {key}")));
        }
        for uv in uvs.as_chunks_mut::<2>().0 {
            if let Some(m) = mapping {
                m.apply(uv, what)?
            } else {
                uv[1] = 1. - uv[1]
            }
        }
        Ok(uvs)
    }
    fn primitive(
        &mut self,
        p: &Object<'_>,
        node_index: usize,
        mesh: &Object<'_>,
        mi: usize,
        copies: usize,
        what: &str,
    ) -> Result<Option<Mesh>> {
        let node = &self.scene.nodes[node_index];
        let mode = if p.contains_key("mode") {
            p.index("mode")
                .filter(|&m| m <= 6)
                .ok_or_else(|| Malformed(format!("{what} mode is invalid")))?
        } else {
            4
        };
        if mode < 4 {
            return Ok(None);
        }
        let attrs = p
            .object("attributes")
            .ok_or_else(|| Malformed(format!("{what} has no attributes")))?;
        let n = self.store.accessors().len();
        let Some(pos) = attrs.optional("POSITION", n, what)? else {
            return Ok(None);
        };
        let vc = self.store.accessors()[pos].count();
        if vc > self.vertices / copies {
            return Err(LimitExceeded(format!(
                "more than {} vertices",
                self.options.limits.vertices
            )));
        }
        let ix = p.optional("indices", n, what)?;
        let count = ix.map_or(vc, |i| self.store.accessors()[i].count());
        let tris = if mode == 4 {
            count / 3
        } else {
            count.saturating_sub(2)
        };
        if tris > self.triangles / copies {
            return Err(LimitExceeded(format!(
                "more than {} triangles",
                self.options.limits.triangles
            )));
        }
        self.vertices -= vc * copies;
        self.triangles -= tris * copies;
        self.store.draco(p, attrs, pos, ix, mode, what)?;
        let mut positions = self
            .store
            .editable(pos, &["VEC3"], &format!("{what} POSITION"))?;
        let mut normals = self.attribute(attrs, "NORMAL", "VEC3", vc, what)?;
        let material = p.optional("material", self.materials, what)?;
        let (mapping, optional) = material
            .map(|i| self.mappings[i].clone())
            .unwrap_or_default();
        let result = self.uvs(attrs, mapping.as_ref(), vc, what);
        let uvs = if optional {
            result.unwrap_or_default()
        } else {
            result?
        };
        let cards = self.attribute(attrs, "_CARD", "VEC2", vc, what)?;
        let colors = if let Some(ci) = attrs
            .index("COLOR_0")
            .filter(|&i| i < n && self.store.accessors()[i].count() == vc)
        {
            let accessor = self.store.accessors()[ci];
            let kinds = &["VEC3", "VEC4"];
            let label = format!("{what} COLOR_0");
            if self.store.packed_float_view(ci).is_some() {
                self.store
                    .editable(ci, kinds, &label)
                    .map(|v| colors(&v, vc, false))
            } else {
                self.store
                    .floats(ci, kinds, &label)
                    .map(|v| colors(&v, vc, accessor.component == 5123 && accessor.normalized))
            }
            .unwrap_or_default()
        } else {
            Vec::new()
        };
        let mut retained = morph::Targets::default();
        if let Some(raw) = p.get("targets") {
            let limit = self.options.morph_targets;
            let targets = raw
                .array()
                .filter(|a| a.len() <= limit)
                .ok_or_else(|| Malformed(format!("{what} morph targets are invalid")))?;
            let weights = if let Some(w) = &node.weights {
                w.clone()
            } else if let Some(v) = mesh.get("weights") {
                v.array()
                    .filter(|a| a.len() <= limit)
                    .and_then(|a| a.iter().map(scalar).collect())
                    .ok_or_else(|| Malformed(format!("mesh {mi} weights are invalid")))?
            } else {
                Vec::new()
            };
            for (k, (raw, &w)) in targets.iter().zip(&weights).enumerate() {
                if w == 0. {
                    continue;
                }
                let t = raw
                    .object()
                    .ok_or_else(|| Malformed(format!("{what} morph target is not an object")))?;
                for (key, dst) in [("POSITION", &mut positions), ("NORMAL", &mut normals)] {
                    if dst.is_empty() {
                        continue;
                    }
                    let label = format!("{what} target {k}");
                    if let Some(i) = t.optional(key, n, &label)? {
                        if self.store.accessors()[i].count() != vc {
                            return Err(Malformed(format!("{label} count differs from POSITION")));
                        }
                        let delta = self.store.floats(i, &["VEC3"], &format!("{label} {key}"))?;
                        for (v, d) in dst.iter_mut().zip(delta.iter()) {
                            *v += w * d
                        }
                    }
                }
            }
            if self.morphed[node_index] {
                retained.weights = weights;
            }
            for (key, values) in [("positions", &positions), ("normals", &normals)] {
                if values.iter().any(|v| !v.is_finite()) {
                    return Err(Malformed(format!("{what} morphed {key} are not finite")));
                }
            }
        }
        let indices = if let Some(i) = ix {
            if self.store.accessors()[i].element() != "SCALAR" {
                return Err(Malformed(format!("{what} indices are not scalars")));
            }
            let values = self
                .store
                .uints(i, &["SCALAR"], &format!("{what} indices"))?;
            if values.iter().any(|&v| v as usize >= vc) {
                return Err(Malformed(format!("{what} index is out of range")));
            }
            values
        } else {
            (0..vc as u32).collect()
        };
        let indices = triangles(indices, mode);
        if indices.is_empty() {
            return Ok(None);
        }
        let weights =
            self.skeleton
                .weights(node_index, self.scene, attrs, vc, &mut self.store, what)?;
        if self.morphed[node_index]
            && let Some(list) = p.get("targets").and_then(|v| v.array())
        {
            retained.keep(
                &mut self.store,
                list,
                [positions.len(), normals.len()],
                copies,
                &mut self.room,
                what,
            )?;
        }
        let mut mesh = Mesh {
            targets: retained,
            weights,
            name: node.name.clone(),
            positions,
            normals,
            uvs,
            cards,
            colors,
            indices,
            material,
        };
        if node.instances.is_none() {
            if let Some(skin) = node.skin.filter(|_| mesh.weights.skinned) {
                let rest = self.skeleton.rests[skin].map(|rest| rest.place);
                if let Some(rest) = &rest {
                    mesh.bake(rest, what)?
                } else {
                    for v in &mut mesh.cards {
                        *v = v.clamp(-30., 30.)
                    }
                    mesh.check_positions(what)?
                }
                if self.scene.skins[skin].is_mirrored != rest.as_ref().is_some_and(is_mirrored) {
                    flip(&mut mesh.indices)
                }
            } else {
                mesh.bake(&self.skeleton.bind(node_index, self.scene), what)?
            }
        }
        Ok(Some(mesh))
    }
}
impl Instances {
    fn transforms(&self, store: &mut Store<'_>, world: &Matrix) -> Result<Vec<Matrix>> {
        let t = self
            .translation
            .map(|i| store.floats(i, &["VEC3"], "instance TRANSLATION"))
            .transpose()?;
        let q = self
            .rotation
            .map(|i| store.floats(i, &["VEC4"], "instance ROTATION"))
            .transpose()?;
        let s = self
            .scale
            .map(|i| store.floats(i, &["VEC3"], "instance SCALE"))
            .transpose()?;
        let mut out = Vec::with_capacity(self.count);
        for i in 0..self.count {
            let t = t.as_ref().map_or([0.; 3], |v| v.as_chunks::<3>().0[i]);
            let s = s.as_ref().map_or([1.; 3], |v| v.as_chunks::<3>().0[i]);
            let r = if let Some(v) = &q {
                let r = v.as_chunks::<4>().0[i];
                let len = length4(r);
                if (len - 1.).abs() > 0.01 {
                    return Err(Malformed(format!(
                        "instance {i} rotation is not a unit quaternion"
                    )));
                }
                r.map(|n| n / len)
            } else {
                IDENTITY[3]
            };
            let m = product(world, &tqs(t, r, s));
            if !finite(&m) {
                return Err(Malformed(format!("instance {i} transform is not finite")));
            }
            out.push(m);
        }
        Ok(out)
    }
}

fn size_error() -> Error {
    LimitExceeded("model exceeds the payload limits".into())
}
fn word(bytes: &mut Vec<u8>, n: u32) {
    bytes.extend(n.to_le_bytes())
}
fn name(bytes: &mut Vec<u8>, text: &str) {
    word(bytes, text.len() as u32);
    bytes.extend(text.as_bytes());
}
fn floats(bytes: &mut Vec<u8>, values: &[f32]) {
    bytes.extend(values.iter().flat_map(|v| v.to_le_bytes()))
}
fn head(
    materials: &[Material],
    meshes: &[Mesh],
    textures: &[image::Image],
    skeleton: &skin::Skeleton,
    clips: &[animation::Clip],
    has_targets: bool,
) -> Vec<u8> {
    let extended = has_targets
        || materials
            .iter()
            .any(|m| m.surface != Surface::default() || m.normal >= 0 || m.finish >= 0)
        || meshes.iter().any(|m| !m.colors.is_empty());
    let named = !skeleton.joints.is_empty()
        || materials.iter().any(|m| !m.name.is_empty())
        || meshes
            .iter()
            .any(|m| !m.name.is_empty() || !m.cards.is_empty());
    let version = match (extended, named) {
        (true, _) => 3,
        (false, true) => 2,
        (false, false) => 1,
    };
    let mut out = Vec::new();
    for n in [
        0x334d4754,
        version,
        materials.len() as u32,
        textures.len() as u32,
        meshes.len() as u32,
    ] {
        word(&mut out, n)
    }
    if version > 1 {
        for n in [skeleton.joints.len() as u32, clips.len() as u32, 0] {
            word(&mut out, n)
        }
    }
    for m in materials {
        floats(&mut out, &m.color);
        floats(&mut out, &[m.metal, m.rough]);
        word(&mut out, m.texture as u32);
        word(&mut out, m.lighting);
        let surface = m.surface;
        let extra = surface != Surface::default();
        word(
            &mut out,
            u32::from(m.double_sided)
                | (u32::from(!m.name.is_empty()) << 1)
                | (u32::from(extra) << 2)
                | (u32::from(m.normal >= 0) << 8)
                | (u32::from(m.finish >= 0) << 9),
        );
        if !m.name.is_empty() {
            name(&mut out, &m.name)
        }
        if extra {
            word(&mut out, surface.coverage);
            word(&mut out, surface.cutoff.to_bits());
            word(&mut out, surface.wrap);
            floats(&mut out, &surface.emission);
            word(&mut out, surface.emission_texture as u32);
            word(&mut out, surface.emission_wrap)
        }
        if m.normal >= 0 {
            word(&mut out, m.normal as u32);
            word(&mut out, m.scale.to_bits())
        }
        if m.finish >= 0 {
            word(&mut out, m.finish as u32)
        }
    }
    out
}
fn body_size(meshes: &[Mesh], textures: &[image::Image]) -> usize {
    let images = textures.iter().map(|image| 8 + image.pixels.len());
    let meshes = meshes.iter().map(|m| {
        let name = if m.name.is_empty() {
            0
        } else {
            4 + m.name.len()
        };
        let values = [
            &m.positions,
            &m.normals,
            &m.uvs,
            &m.cards,
            &m.weights.values,
        ];
        let mut words = 4 + m.indices.len() + values.iter().map(|v| v.len()).sum::<usize>();
        if !m.targets.deltas.is_empty() {
            let deltas = m.targets.deltas.iter().map(|[p, n]| 1 + p.len() + n.len());
            words += 1 + m.targets.weights.len() + deltas.sum::<usize>();
        }
        name + 4 * words + 2 * m.weights.joints.len() + m.colors.len()
    });
    images.chain(meshes).sum()
}
fn tail(
    scene: &Scene,
    skeleton: &skin::Skeleton,
    clips: &[animation::Clip],
    morphs: &[morph::MorphClip],
    has_targets: bool,
) -> Vec<u8> {
    let mut out = Vec::new();
    for j in &skeleton.joints {
        let n = &scene.nodes[j.node];
        name(&mut out, &j.name);
        word(&mut out, j.parent.map_or(u32::MAX, |i| i as u32));
        floats(&mut out, &n.translation);
        floats(&mut out, &n.rotation);
        floats(&mut out, &n.scale);
        floats(&mut out, j.inverse.as_flattened());
    }
    for clip in clips {
        name(&mut out, &clip.name);
        word(&mut out, clip.duration.to_bits());
        word(&mut out, clip.tracks.len() as u32);
        word(&mut out, 0);
        for (j, t) in &clip.tracks {
            word(&mut out, *j as u32);
            word(&mut out, t.times.len() as u32);
            let mut flags = 0;
            for (i, v) in t.values.iter().enumerate() {
                if !v.is_empty() {
                    flags |= 1 << i
                }
            }
            word(&mut out, flags);
            floats(&mut out, &t.times);
            for v in &t.values {
                floats(&mut out, v)
            }
        }
    }
    if has_targets {
        word(&mut out, morphs.len() as u32);
        for clip in morphs {
            name(&mut out, &clip.name);
            word(&mut out, clip.duration.to_bits());
            word(&mut out, clip.tracks.len() as u32);
            for (mesh, track) in &clip.tracks {
                word(&mut out, *mesh as u32);
                word(&mut out, track.times.len() as u32);
                floats(&mut out, &track.times);
                floats(&mut out, &track.weights);
            }
        }
    }
    out
}
fn encode(
    mut out: Vec<u8>,
    meshes: Vec<Mesh>,
    textures: Vec<image::Image>,
    tail: &[u8],
    size: usize,
) -> Result<Vec<u8>> {
    out.try_reserve_exact(size - out.len())
        .map_err(|_| size_error())?;
    for image in textures {
        word(&mut out, image.width as u32);
        word(&mut out, image.height as u32);
        out.extend_from_slice(&image.pixels);
    }
    for m in meshes {
        let flags = u32::from(!m.normals.is_empty())
            | (u32::from(!m.uvs.is_empty()) << 1)
            | (u32::from(!m.weights.joints.is_empty()) << 2)
            | (u32::from(!m.name.is_empty()) << 3)
            | (u32::from(!m.cards.is_empty()) << 4)
            | (u32::from(!m.colors.is_empty()) << 5)
            | (u32::from(!m.targets.deltas.is_empty()) << 6);
        word(&mut out, (m.positions.len() / 3) as u32);
        word(&mut out, (m.indices.len() / 3) as u32);
        word(&mut out, flags);
        word(&mut out, m.material.map_or(u32::MAX, |n| n as u32));
        if !m.name.is_empty() {
            name(&mut out, &m.name)
        }
        for v in [m.positions, m.normals, m.uvs] {
            floats(&mut out, &v)
        }
        out.extend(m.weights.joints.into_iter().flat_map(|v| v.to_le_bytes()));
        for v in [m.weights.values, m.cards] {
            floats(&mut out, &v)
        }
        out.extend_from_slice(&m.colors);
        if !m.targets.deltas.is_empty() {
            word(&mut out, m.targets.deltas.len() as u32);
            floats(&mut out, &m.targets.weights);
            for [p, n] in m.targets.deltas {
                word(
                    &mut out,
                    u32::from(!p.is_empty()) | u32::from(!n.is_empty()) << 1,
                );
                floats(&mut out, &p);
                floats(&mut out, &n);
            }
        }
        out.extend(m.indices.iter().flat_map(|v| v.to_le_bytes()));
    }
    out.extend_from_slice(tail);
    debug_assert_eq!(out.len(), size);
    Ok(out)
}
pub fn encoded_payload(
    data: &[u8],
    options: Options,
    resolve: Option<&Resolver<'_>>,
) -> Result<Vec<u8>> {
    build_payload(data, options, resolve.map(ResourceSource::Local))
}

pub fn encoded_payload_with_budget(
    data: &[u8],
    options: Options,
    resolve: &BoundedResolver<'_>,
) -> Result<Vec<u8>> {
    build_payload(data, options, Some(ResourceSource::Bounded(resolve)))
}

fn build_payload(
    data: &[u8],
    options: Options,
    resolve: Option<ResourceSource<'_>>,
) -> Result<Vec<u8>> {
    let Container { root, bin } = container(data, options)?;
    let mut store = Store::new(&root, bin, options, resolve)?;
    let scene = Scene::new(&root, &mut store, options)?;
    let limits = options.limits;
    let animations = animation::Animations::new(&root, scene.nodes.len(), &store, options)?;
    let mesh_list = root.list("meshes", limits.meshes.saturating_mul(4).max(1))?;
    let skeleton = skin::Skeleton::new(&scene, &mesh_list, &animations.animated, limits)?;
    let mut bindings = morph::Bindings::default();
    let material_list = root.list("materials", limits.materials)?;
    let mut textures = Textures::new(&root, options)?;
    let mut materials = material_list
        .iter()
        .enumerate()
        .map(|(i, m)| material(m, i, options, &mut textures, &store, resolve))
        .collect::<Result<Vec<_>>>()?;
    let paintings = textures.decoded.len();
    for (i, (m, &o)) in materials.iter_mut().zip(&material_list).enumerate() {
        emission(m, o, i, &mut textures, &store, resolve)
    }
    for (i, (m, &o)) in materials.iter_mut().zip(&material_list).enumerate() {
        maps(m, o, i, &mut textures, &store, resolve)?
    }
    let shared: std::collections::HashSet<i32> = materials
        .iter()
        .flat_map(|m| [m.texture, m.surface.emission_texture, m.finish])
        .filter(|&id| id >= 0)
        .collect();
    for m in &mut materials {
        if m.normal >= 0 && m.normal != m.texture {
            if shared.contains(&m.normal) {
                m.normal = textures.raise_copy(m.normal as usize)
            } else {
                textures.raise(m.normal as usize)
            }
        }
    }
    let mut users = std::collections::HashMap::<usize, Vec<_>>::new();
    let mut builder = Builder {
        scene: &scene,
        morphed: &animations.morphed,
        room: options.morph_bytes,
        skeleton: &skeleton,
        mappings: materials
            .iter()
            .map(|m| (m.mapping.clone(), m.optional_uv))
            .collect(),
        store,
        options,
        vertices: limits.vertices,
        triangles: limits.triangles,
        materials: materials.len(),
    };
    let mut meshes = Vec::new();
    let mut default_material = None;
    for hidden in [false, true] {
        if !meshes.is_empty() {
            break;
        }
        for &i in &scene.order {
            let node = &scene.nodes[i];
            if !node.active || node.hidden != hidden {
                continue;
            }
            let Some(mi) = node.mesh else { continue };
            let mesh = mesh_list[mi];
            let primitives = mesh.list("primitives", limits.meshes)?;
            let copies = node.instances.as_ref().map_or(1, |v| v.count);
            let mut transforms = None;
            for (pi, p) in primitives.iter().enumerate() {
                let what = format!("mesh {mi} primitive {pi}");
                let Some(mut m) = builder.primitive(p, i, mesh, mi, copies, &what)? else {
                    continue;
                };
                if copies > limits.meshes - meshes.len() {
                    return Err(LimitExceeded(format!(
                        "more than {} primitives",
                        limits.meshes
                    )));
                }
                if let Some(id) = m.material
                    && material_list[id]
                        .object("extensions")
                        .is_some_and(|ext| ext.contains_key("KHR_materials_transmission"))
                    && let Some(attrs) = p.object("attributes")
                {
                    let start = meshes.len();
                    users
                        .entry(id)
                        .or_default()
                        .extend((start..start + copies).map(|index| (index, attrs)));
                }
                if m.material.is_none() {
                    m.material = Some(*default_material.get_or_insert_with(|| {
                        let i = materials.len();
                        materials.push(Material::default());
                        i
                    }));
                }
                if let Some(instances) = &node.instances {
                    if transforms.is_none() {
                        transforms = Some(
                            instances.transforms(&mut builder.store, &skeleton.bind(i, &scene))?,
                        )
                    }
                    for t in transforms.iter().flatten() {
                        let mut copy = m.clone();
                        copy.bake(t, &what)?;
                        bindings.bind(i, copy.targets.deltas.len(), meshes.len(), &what)?;
                        meshes.push(copy);
                    }
                } else {
                    bindings.bind(i, m.targets.deltas.len(), meshes.len(), &what)?;
                    meshes.push(m)
                }
            }
        }
    }
    if meshes.is_empty() {
        return Err(Malformed("model has no triangle meshes".into()));
    }
    let clips = animations.clips(&mut builder.store, &skeleton, limits)?;
    let morphs = bindings.clips(
        &animations,
        &clips,
        &mut builder.store,
        limits,
        &mut builder.room,
    )?;
    let original_count = textures.decoded.len();
    let mut originals = Vec::new();
    let mut coordinates = Vec::new();
    for (i, (m, &o)) in materials.iter_mut().zip(&material_list).enumerate() {
        let Some(uses) = users.get(&i) else { continue };
        let original = (i, m.color[3], m.texture, m.surface);
        if let Some(changes) =
            transmission(m, o, &mut textures, &mut builder, uses, &meshes, resolve)
        {
            for (index, values) in changes {
                coordinates.push((index, std::mem::replace(&mut meshes[index].uvs, values)));
            }
            originals.push(original);
        }
    }
    textures.finish_glass();
    let mut alphas = Vec::new();
    if !originals.is_empty() {
        for (index, mesh) in meshes.iter_mut().enumerate() {
            if !mesh.colors.is_empty()
                && let Some(id) = mesh.material
                && let Ok(pos) = originals.binary_search_by_key(&id, |item| item.0)
                && originals[pos].3.coverage == 0
            {
                let old = mesh
                    .colors
                    .chunks_exact_mut(4)
                    .map(|p| std::mem::replace(&mut p[3], 255))
                    .collect::<Vec<_>>();
                alphas.push((index, old));
            }
        }
    }
    let has_targets = meshes.iter().any(|m| !m.targets.deltas.is_empty());
    let tail = tail(&scene, &skeleton, &clips, &morphs, has_targets);
    let measure = |materials: &[Material], meshes: &[Mesh], textures: &[image::Image]| {
        let head = head(materials, meshes, textures, &skeleton, &clips, has_targets);
        let size = head.len() + body_size(meshes, textures) + tail.len();
        (head, size)
    };
    let mut packed = measure(&materials, &meshes, &textures.decoded);
    if packed.1 > limits.payload_bytes && !originals.is_empty() {
        for (i, alpha, texture, surface) in originals.drain(..) {
            let m = &mut materials[i];
            (m.color[3], m.texture, m.surface) = (alpha, texture, surface);
        }
        for (index, values) in coordinates.drain(..) {
            meshes[index].uvs = values;
        }
        for (index, old) in alphas.drain(..) {
            for (p, alpha) in meshes[index].colors.chunks_exact_mut(4).zip(old) {
                p[3] = alpha;
            }
        }
        textures.decoded.truncate(original_count);
        packed = measure(&materials, &meshes, &textures.decoded);
    }
    drop((originals, coordinates, alphas));
    if packed.1 > limits.payload_bytes {
        for (m, &o) in materials.iter_mut().zip(&material_list) {
            if m.finish >= paintings as i32 {
                average(m, o, &mut textures, &builder.store, resolve)?;
                m.finish = -1
            }
            if m.normal >= paintings as i32 {
                m.normal = -1
            }
            if m.surface.emission_texture >= paintings as i32 {
                m.surface.emission_texture = -1;
                m.surface.emission = [0.; 3];
                m.surface.emission_wrap = 0;
            }
        }
        for mesh in &mut meshes {
            mesh.colors.clear()
        }
        textures.decoded.truncate(paintings);
        packed = measure(&materials, &meshes, &textures.decoded);
        if packed.1 > limits.payload_bytes {
            return Err(size_error());
        }
    }
    let faces: Vec<_> = meshes
        .iter()
        .map(|mesh| {
            let is_lit = mesh.material.is_some_and(|i| materials[i].lighting != 4);
            if is_lit && mesh.normals.is_empty() {
                mesh.faces()
            } else {
                None
            }
        })
        .collect();
    let mut added = [0, 0];
    for (mesh, faces) in meshes.iter_mut().zip(&faces) {
        if let Some(Faces { repeated, .. }) = faces {
            added[0] += repeated.len();
            added[1] += repeated.len() * mesh.row_bytes()
        }
    }
    if added[0] <= builder.vertices && added[1] <= limits.payload_bytes - packed.1 {
        for (mesh, faces) in meshes.iter_mut().zip(faces) {
            if let Some(faces) = faces {
                mesh.split(faces)
            }
        }
        packed = measure(&materials, &meshes, &textures.decoded);
    }
    let (head, size) = packed;
    let invalid = || Malformed("model does not form a valid payload".into());
    if materials.len() > limits.materials
        || textures.decoded.len() > limits.textures
        || meshes.len() > limits.meshes
    {
        return Err(size_error());
    }
    if skeleton
        .joints
        .iter()
        .any(|j| j.name.len() > limits.name_bytes)
        || clips.iter().any(|c| c.name.len() > limits.name_bytes)
        || morphs.iter().any(|c| c.name.len() > limits.name_bytes)
    {
        return Err(invalid());
    }
    drop((builder.store, clips, morphs));
    let out = encode(head, meshes, textures.decoded, &tail, size)?;
    use loom_model_payload::Error as ModelError;
    loom_model_payload::decode(&out, limits).map_err(|e| match e {
        ModelError::LimitExceeded => size_error(),
        ModelError::Empty => Malformed("model has no triangle meshes".into()),
        ModelError::Malformed => invalid(),
    })?;
    Ok(out)
}
