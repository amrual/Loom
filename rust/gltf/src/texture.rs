use super::{
    image::{Image, decode},
    json::Value,
    scene::vector,
    *,
};
use std::collections::HashMap;

#[derive(Clone, PartialEq)]
pub(super) struct Mapping {
    pub key: String,
    offset: [f64; 2],
    u: [f64; 2],
    v: [f64; 2],
}
impl Default for Mapping {
    fn default() -> Self {
        Self {
            key: "TEXCOORD_0".into(),
            offset: [0., 0.],
            u: [1., 0.],
            v: [0., 1.],
        }
    }
}
impl Mapping {
    pub fn read(info: &Object<'_>, what: &str) -> Result<Option<Self>> {
        let empty = Object::new();
        let ex = if let Some(v) = info.get("extensions") {
            v.object()
                .ok_or_else(|| Malformed(format!("{what} extensions is invalid")))?
        } else {
            &empty
        };
        let raw = ex.get("KHR_texture_transform");
        if raw.is_none() && !info.contains_key("texCoord") {
            return Ok(None);
        }
        let label = format!("{what} KHR_texture_transform");
        let mapping = if let Some(v) = raw {
            v.object()
                .ok_or_else(|| Malformed(format!("{label} is invalid")))?
        } else {
            &empty
        };
        let fallback = info.optional("texCoord", usize::MAX, what)?.unwrap_or(0);
        let set = mapping
            .optional("texCoord", usize::MAX, &label)?
            .unwrap_or(fallback);
        let pair = |key: &str, default| -> Result<[f64; 2]> {
            let Some(v) = mapping.get(key) else {
                return Ok([default; 2]);
            };
            Ok(vector::<2>(v)
                .ok_or_else(|| Malformed(format!("{label} {key} is invalid")))?
                .map(f64::from))
        };
        let offset = pair("offset", 0.)?;
        let [sx, sy] = pair("scale", 1.)?;
        let angle = if let Some(v) = mapping.get("rotation") {
            v.number()
                .ok_or_else(|| Malformed(format!("{label} rotation is invalid")))?
        } else {
            0.
        };
        let (s, c) = angle.sin_cos();
        Ok(Some(Self {
            key: format!("TEXCOORD_{set}"),
            offset,
            u: [c * sx, -s * sx],
            v: [s * sy, c * sy],
        }))
    }
    pub fn apply(&self, uv: &mut [f32; 2], what: &str) -> Result<()> {
        let [u, v] = uv.map(f64::from);
        let axis = |i: usize| self.u[i] * u + self.v[i] * v + self.offset[i];
        *uv = [axis(0) as f32, (1. - axis(1)) as f32];
        if !uv.iter().all(|v| v.is_finite()) {
            return Err(Malformed(format!(
                "{what} transformed {} is not finite",
                self.key
            )));
        }
        Ok(())
    }
}

fn texel(at: usize, source: usize, target: usize) -> usize {
    (at * source + source / 2) / target
}
fn needs_raise(pixels: &[u8]) -> bool {
    pixels.chunks_exact(4).all(|p| p[2] == 0)
}
fn raise_pixels(pixels: &mut [u8]) {
    for p in pixels.chunks_exact_mut(4) {
        let x = p[0] as f32 / 127.5 - 1.;
        let y = p[1] as f32 / 127.5 - 1.;
        p[2] = (((1. - x * x - y * y).max(0.).sqrt() + 1.) * 127.5).round() as u8;
    }
}

pub(super) struct Textures<'r, 'a> {
    root: &'r Object<'a>,
    pub entries: Vec<&'r Object<'a>>,
    images: Vec<&'r Object<'a>>,
    options: Options,
    cache: HashMap<(usize, bool), i32>,
    normals: HashMap<usize, i32>,
    finishes: HashMap<(Option<usize>, u32, Option<usize>), i32>,
    glass: HashMap<(i32, i32, Option<usize>, u32, u32), Option<i32>>,
    glass_sources: HashMap<usize, Image>,
    glass_bytes: usize,
    averages: HashMap<usize, Option<(f32, f32)>>,
    room: usize,
    pub decoded: Vec<Image>,
    coords: Option<HashMap<usize, std::collections::HashSet<&'r str>>>,
}
impl<'r, 'a> Textures<'r, 'a> {
    pub fn new(root: &'r Object<'a>, options: Options) -> Result<Self> {
        Ok(Self {
            root,
            entries: root.list("textures", options.images)?,
            images: root.list("images", options.images)?,
            options,
            cache: HashMap::new(),
            normals: HashMap::new(),
            finishes: HashMap::new(),
            glass: HashMap::new(),
            glass_sources: HashMap::new(),
            glass_bytes: 0,
            averages: HashMap::new(),
            room: options.limits.texture_bytes,
            decoded: Vec::new(),
            coords: None,
        })
    }
    pub fn provides(&mut self, material: usize, key: &str) -> bool {
        let coords = self.coords.get_or_insert_with(|| {
            let mut sets = HashMap::<usize, std::collections::HashSet<&str>>::new();
            for mesh in self
                .root
                .get("meshes")
                .and_then(Value::array)
                .unwrap_or_default()
                .iter()
                .filter_map(Value::object)
            {
                for p in mesh
                    .get("primitives")
                    .and_then(Value::array)
                    .unwrap_or_default()
                    .iter()
                    .filter_map(Value::object)
                {
                    if let Some(index) = p.index("material") {
                        let attrs = p.object("attributes");
                        sets.entry(index)
                            .and_modify(|s| {
                                s.retain(|name| attrs.is_some_and(|a| a.contains_key(*name)))
                            })
                            .or_insert_with(|| {
                                attrs
                                    .into_iter()
                                    .flat_map(|a| a.keys().map(|k| k.as_ref()))
                                    .collect()
                            });
                    }
                }
            }
            sets
        });
        coords.get(&material).is_some_and(|s| s.contains(key))
    }
    pub fn wrap(&self, i: usize) -> u32 {
        let Some(sampler) = self
            .entries
            .get(i)
            .and_then(|t| t.index("sampler"))
            .and_then(|i| self.root.get("samplers")?.array()?.get(i)?.object())
        else {
            return 0;
        };
        let code = |key: &str| match sampler.index(key) {
            Some(33071) => 1,
            Some(33648) => 2,
            _ => 0,
        };
        code("wrapS") | code("wrapT") << 2
    }
    fn source(&self, i: usize) -> Option<usize> {
        let t = self.entries.get(i)?;
        let index = |o: &Object<'_>| o.index("source").filter(|&n| n < self.images.len());
        index(t).or_else(|| {
            let ex = t.object("extensions")?;
            ["EXT_texture_webp", "KHR_texture_basisu", "MSFT_texture_dds"]
                .iter()
                .find_map(|k| index(ex.object(k)?))
        })
    }
    fn image(
        &self,
        i: usize,
        store: &Store<'_>,
        resolve: Option<ResourceSource<'_>>,
        alpha: bool,
        dimension: usize,
    ) -> Result<Option<Image>> {
        let mut options = self.options;
        options.limits.texture_dimension = dimension;
        let m = self.images[i];
        if let Some(v) = m.optional("bufferView", store.view_count(), &format!("image {i}"))? {
            return Ok(store
                .view(v)
                .filter(|d| d.len() <= self.options.image_bytes)
                .and_then(|d| decode(d, options, alpha)));
        }
        let Some(uri) = m.string("uri") else {
            return Ok(None);
        };
        match buffers::load(uri, self.options.image_bytes, resolve) {
            Ok(data) => Ok(decode(&data, options, alpha)),
            Err(Unsupported(_) | LimitExceeded(_)) => Ok(None),
            Err(e) => Err(e),
        }
    }
    pub fn load(
        &mut self,
        texture: usize,
        store: &Store<'_>,
        resolve: Option<ResourceSource<'_>>,
        alpha: bool,
    ) -> Result<i32> {
        let Some(i) = self.source(texture) else {
            return Ok(-1);
        };
        let key = (i, alpha);
        if let Some(&id) = self.cache.get(&key) {
            return Ok(id);
        }
        self.cache.insert(key, -1);
        let sibling = self.cache.get(&(i, !alpha)).copied().unwrap_or(-1);
        let full = self.decoded.len() >= self.options.limits.textures;
        if full && sibling < 0 {
            return Ok(-1);
        }
        let Some(image) = self.image(
            i,
            store,
            resolve,
            alpha,
            self.options.limits.texture_dimension,
        )?
        else {
            return Ok(-1);
        };
        let id = if sibling >= 0 && self.decoded[sibling as usize] == image {
            sibling
        } else {
            if full || image.pixels.len() > self.room {
                return Ok(-1);
            }
            self.room -= image.pixels.len();
            let id = self.decoded.len() as i32;
            self.decoded.push(image);
            id
        };
        self.cache.insert(key, id);
        Ok(id)
    }

    pub fn raise(&mut self, idx: usize) {
        let pixels = &mut self.decoded[idx].pixels;
        if needs_raise(pixels) {
            raise_pixels(pixels);
        }
    }
    pub fn raise_copy(&mut self, idx: usize) -> i32 {
        if let Some(&id) = self.normals.get(&idx) {
            return id;
        }
        let source = &self.decoded[idx];
        if !needs_raise(&source.pixels) {
            return idx as i32;
        }
        let size = source.pixels.len();
        if self.decoded.len() >= self.options.limits.textures || size > self.room {
            return -1;
        }
        let mut pixels = source.pixels.clone();
        let (width, height) = (source.width, source.height);
        raise_pixels(&mut pixels);
        self.room -= size;
        let id = self.decoded.len() as i32;
        self.decoded.push(Image {
            width,
            height,
            pixels,
        });
        self.normals.insert(idx, id);
        id
    }
    pub fn average(
        &mut self,
        ti: usize,
        store: &Store<'_>,
        resolve: Option<ResourceSource<'_>>,
    ) -> Result<Option<(f32, f32)>> {
        let Some(i) = self.source(ti) else {
            return Ok(None);
        };
        if let Some(&avg) = self.averages.get(&i) {
            return Ok(avg);
        }
        let Some(img) = self.image(i, store, resolve, false, 32)? else {
            self.averages.insert(i, None);
            return Ok(None);
        };
        if !(1..=32).contains(&img.width) || !(1..=32).contains(&img.height) {
            return Ok(None);
        }
        let mut g = 0f32;
        let mut b = 0f32;
        for p in img.pixels.chunks_exact(4) {
            g += f32::from(p[1]);
            b += f32::from(p[2])
        }
        let scale = 1. / (255. * (img.width * img.height) as f32);
        let avg = Some((g * scale, b * scale));
        let obj = self.images[i];
        if resolve.is_none()
            || obj.contains_key("bufferView")
            || obj.string("uri").is_some_and(|s| s.starts_with("data:"))
        {
            self.averages.insert(i, avg);
        }
        Ok(avg)
    }
    pub fn finish_glass(&mut self) {
        self.glass_sources.clear();
        self.glass_bytes = 0;
    }
    pub fn glass(
        &mut self,
        base: i32,
        finish: i32,
        map: Option<usize>,
        amount: f32,
        metal: f32,
        store: &Store<'_>,
        resolve: Option<ResourceSource<'_>>,
    ) -> Option<i32> {
        let source = match map {
            Some(ti) => Some(self.source(ti)?),
            None => None,
        };
        let key = (base, finish, source, amount.to_bits(), metal.to_bits());
        if let Some(&cached) = self.glass.get(&key) {
            return cached;
        }
        self.glass.insert(key, None);
        if self.decoded.len() >= self.options.limits.textures || self.room < 4 {
            return None;
        }
        let transmission = if let Some(i) = source {
            if !self.glass_sources.contains_key(&i) {
                let image = self
                    .image(
                        i,
                        store,
                        resolve,
                        false,
                        self.options.limits.texture_dimension,
                    )
                    .ok()??;
                let size = image.pixels.len();
                if size > self.room {
                    return None;
                }
                if size > self.room - self.glass_bytes {
                    self.finish_glass();
                }
                self.glass_bytes += size;
                self.glass_sources.insert(i, image);
            }
            self.glass_sources.get(&i)
        } else {
            None
        };
        let base = self.decoded.get(base as usize);
        let finish = self.decoded.get(finish as usize);
        let images = [base, finish, transmission];
        let width = images.iter().flatten().map(|img| img.width).max()?;
        let height = images.iter().flatten().map(|img| img.height).max()?;
        let size = width
            .checked_mul(height)?
            .checked_mul(4)
            .filter(|&n| n <= self.room)?;
        let mut pixels = Vec::with_capacity(size);
        let mut changed = false;
        for y in 0..height {
            for x in 0..width {
                let [ink, surface, light] = images.map(|img| {
                    img.map_or([255; 4], |img| {
                        let at =
                            texel(y, img.height, height) * img.width + texel(x, img.width, width);
                        img.pixels.as_chunks::<4>().0[at]
                    })
                });
                let pass =
                    amount * (light[0] as f32 / 255.) * (1. - metal * (surface[2] as f32 / 255.));
                let pixel = ink.map(|v| (v as f32 * (1. - pass)).round() as u8);
                changed |= pixel != ink;
                pixels.extend(pixel);
            }
        }
        if !changed {
            return None;
        }
        self.room -= size;
        if self.glass_bytes > self.room {
            self.finish_glass();
        }
        let index = self.decoded.len() as i32;
        self.decoded.push(Image {
            width,
            height,
            pixels,
        });
        self.glass.insert(key, Some(index));
        Some(index)
    }
    pub fn finish(
        &mut self,
        ao: Option<usize>,
        strength: f32,
        mr: Option<usize>,
        store: &Store<'_>,
        resolve: Option<ResourceSource<'_>>,
    ) -> Result<i32> {
        let shade = ao.and_then(|i| self.source(i));
        let gloss = mr.and_then(|i| self.source(i));
        if shade.is_none() && gloss.is_none() {
            return Ok(-1);
        }
        if let Some(i) = mr
            && shade == gloss
            && strength == 1.
        {
            return self.load(i, store, resolve, false);
        }
        let key = (
            shade,
            if strength == 0. {
                0
            } else {
                strength.to_bits()
            },
            gloss,
        );
        if let Some(&id) = self.finishes.get(&key) {
            return Ok(id);
        }
        self.finishes.insert(key, -1);
        if self.decoded.len() >= self.options.limits.textures {
            return Ok(-1);
        }
        let fetch = |i| {
            self.image(
                i,
                store,
                resolve,
                false,
                self.options.limits.texture_dimension,
            )
        };
        let sources = [
            shade.map(fetch).transpose()?.flatten(),
            gloss.map(fetch).transpose()?.flatten(),
        ];
        if gloss.is_some() && sources[1].is_none() {
            return Ok(-1);
        }
        let Some(width) = sources.iter().flatten().map(|img| img.width).max() else {
            return Ok(-1);
        };
        let height = sources
            .iter()
            .flatten()
            .map(|img| img.height)
            .max()
            .unwrap_or(0);
        let Some(size) = width
            .checked_mul(height)
            .and_then(|n| n.checked_mul(4))
            .filter(|&n| n <= self.room)
        else {
            return Ok(-1);
        };
        let mut pixels = vec![255; size];
        for (i, source) in sources.iter().enumerate() {
            let Some(img) = source else { continue };
            for y in 0..height {
                let row = texel(y, img.height, height) * img.width;
                for x in 0..width {
                    let from = (row + texel(x, img.width, width)) * 4;
                    let to = (y * width + x) * 4;
                    if i == 0 {
                        pixels[to] =
                            (255. - strength * f32::from(255 - img.pixels[from])).round() as u8
                    } else {
                        pixels[to + 1..to + 3].copy_from_slice(&img.pixels[from + 1..from + 3])
                    }
                }
            }
        }
        self.room -= size;
        let index = self.decoded.len() as i32;
        self.decoded.push(Image {
            width,
            height,
            pixels,
        });
        self.finishes.insert(key, index);
        Ok(index)
    }
}
