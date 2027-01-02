use super::{PaintError, Painter, corners};
use crate::{
    geometry::Edges,
    list::Error,
    picture_layer::PictureLayer,
};
use loom_glass::{
    half_round, layout as ul,
    program::{MAGIC, MAX_BYTES, MAX_IMAGES, MAX_SIDE, MAX_STEPS, MAX_TEXTURES},
};
use loom_pixels::{Area, polygon_coverage};
use std::num::NonZero;
use std::sync::{Mutex, OnceLock};

fn lens_workers(work: usize, items: usize) -> usize {
    const MIN_PAR_WORK: usize = 1 << 20;
    const WORK_PER_WORKER: usize = 1 << 18;
    const MAX_LENS_WORKERS: usize = 12;
    if work < MIN_PAR_WORK || items < 2 {
        return 1;
    }
    let wanted = (work / WORK_PER_WORKER).min(items).min(MAX_LENS_WORKERS);
    if wanted < 2 {
        1
    } else {
        wanted.min(std::thread::available_parallelism().map_or(1, NonZero::get))
    }
}

fn par_strips<T: Send>(
    parts: impl ExactSizeIterator<Item = T> + Send,
    n_workers: usize,
    work: impl Fn(T) + Sync,
) {
    let total = parts.len();
    if n_workers < 2 || total < 2 {
        parts.for_each(work);
        return;
    }
    let helpers = n_workers.min(total) - 1;
    let queue = Mutex::new(parts);
    let run = || {
        while let Some(part) = queue.lock().ok().and_then(|mut q| q.next()) {
            work(part);
        }
    };
    std::thread::scope(|scope| {
        for _ in 0..helpers {
            let _ = std::thread::Builder::new().spawn_scoped(scope, run);
        }
        run();
    });
}

fn strip_rows(total_rows: usize, n_workers: usize, min_strip: usize) -> usize {
    if n_workers < 2 {
        total_rows.max(1)
    } else {
        (total_rows / (n_workers * 4)).max(min_strip)
    }
}

const U8_NORM: [f32; 256] = {
    let mut table = [0.0f32; 256];
    let mut i = 0;
    while i < 256 {
        table[i] = i as f32 / 255.;
        i += 1;
    }
    table
};

fn r8_half() -> &'static [f32; 256] {
    static TABLE: OnceLock<[f32; 256]> = OnceLock::new();
    TABLE.get_or_init(|| std::array::from_fn(|i| half_round(U8_NORM[i])))
}

const MAX_TOTAL_STEPS: usize = 1024;
const MAX_TEXTURE_BYTES: u64 = 1 << 30;
const MAX_BINDINGS: usize = 9;
const MAX_UNIFORM: usize = 16384;
const MAX_STORAGE: usize = 1 << 16;
const MAX_WORKGROUPS: u32 = (MAX_SIDE as u32).div_ceil(8) + 1;
const MAX_COORDINATE: f32 = 1e6;
const MAX_ELEMENTS: f32 = 16.;
const MAX_SEGMENTS: f32 = 2048.;
const MAX_SIGMA: f32 = 32.;
const EPS: f32 = 0.00010001659393310547;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Format {
    Rgba8,
    Rgba16F,
    R32F,
    R8,
}

impl Format {
    fn from_u32(v: u32) -> Option<Self> {
        match v {
            0 => Some(Self::Rgba8),
            1 => Some(Self::Rgba16F),
            2 => Some(Self::R32F),
            3 => Some(Self::R8),
            _ => None,
        }
    }

    fn bytes_per_texel(self) -> u64 {
        match self {
            Self::Rgba8 | Self::R32F => 4,
            Self::Rgba16F => 8,
            Self::R8 => 1,
        }
    }
}

#[derive(Clone, Copy)]
struct TextureDesc {
    width: u32,
    height: u32,
    format: Format,
    mips: u32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Target {
    Frame,
    Texture(usize, u32),
    Image,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Blend {
    Replace,
    SourceOver,
}

enum Binding {
    Frame,
    Texture(usize),
    TextureMip(usize, u32),
    Image(usize),
    LinearSampler,
    Uniform(Vec<f32>),
    Storage(Vec<f32>),
    Target,
}

enum StepKind {
    Compute { workgroups: [u32; 2] },
    Draw { blend: Blend, area: Option<[f32; 4]> },
}

struct Step {
    entry: u32,
    target: Target,
    kind: StepKind,
    bindings: Vec<Binding>,
}

enum ImageContent {
    Pixels(Vec<u8>),
    Steps {
        textures: Vec<TextureDesc>,
        steps: Vec<Step>,
    },
}

struct ImageDef {
    desc: TextureDesc,
    content: ImageContent,
}

struct Program {
    bounds: [f32; 4],
    textures: Vec<TextureDesc>,
    images: Vec<ImageDef>,
    steps: Vec<Step>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Slot {
    Sampled,
    Loaded,
    Sampler,
    Uniform(usize),
    Storage(usize),
    Output(Format),
}

const GLASS_SLOTS: &[Slot] = &[
    Slot::Sampled,
    Slot::Sampler,
    Slot::Uniform(332),
    Slot::Uniform(52),
    Slot::Sampled,
    Slot::Uniform(4),
];
const CONTROL_SLOTS: &[Slot] = &[
    Slot::Sampled,
    Slot::Sampler,
    Slot::Uniform(332),
    Slot::Uniform(52),
    Slot::Sampled,
    Slot::Uniform(4),
    Slot::Uniform(84),
    Slot::Sampled,
    Slot::Loaded,
];
const PYRAMID8_SLOTS: &[Slot] = &[
    Slot::Sampled,
    Slot::Output(Format::Rgba8),
    Slot::Uniform(16),
    Slot::Sampler,
];
const PYRAMID16_SLOTS: &[Slot] = &[
    Slot::Sampled,
    Slot::Output(Format::Rgba16F),
    Slot::Uniform(16),
    Slot::Sampler,
];
const OPACITY_SLOTS: &[Slot] = &[Slot::Sampled, Slot::Sampled, Slot::Uniform(4)];

fn entry_spec(shader: u32, entry: u32) -> Option<(bool, &'static [Slot])> {
    use Format::{R32F, Rgba16F, Rgba8};
    use Slot::{Loaded, Output, Storage, Uniform};
    Some(match (shader, entry) {
        (1, 1) | (2, 2) | (2, 3) => (false, GLASS_SLOTS),
        (3, 4..=9) => (false, CONTROL_SLOTS),
        (4, 10..=13) => (true, PYRAMID8_SLOTS),
        (5, 10..=13) => (true, PYRAMID16_SLOTS),
        (6, 14) => (true, &[Storage(8196), Output(R32F)]),
        (6, 15) => (true, &[Uniform(16), Output(R32F), Loaded]),
        (6, 16) => (true, &[Uniform(16), Output(Rgba16F), Loaded, Loaded]),
        (6, 17) | (6, 18) => (true, &[Uniform(16), Output(Rgba16F)]),
        (6, 19) => (true, &[Uniform(16), Output(Rgba16F), Loaded, Loaded]),
        (6, 20) => (true, &[Uniform(16), Output(Rgba16F), Loaded]),
        (7, 21) | (7, 22) => (false, OPACITY_SLOTS),
        (8, 23) => (true, &[Uniform(4), Output(Rgba8), Loaded]),
        (8, 24) => (true, &[Uniform(4), Output(Rgba8), Loaded, Loaded]),
        (8, 25) => (true, &[Uniform(4), Output(R32F), Loaded, Loaded]),
        _ => return None,
    })
}

struct Reader<'a> {
    rest: &'a [u8],
}

impl<'a> Reader<'a> {
    fn take(&mut self, len: usize) -> Option<&'a [u8]> {
        let (head, tail) = self.rest.split_at_checked(len)?;
        self.rest = tail;
        Some(head)
    }

    fn word(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }

    fn words<const N: usize>(&mut self) -> Option<[u32; N]> {
        let data = self.take(N * 4)?.as_chunks::<4>().0;
        Some(std::array::from_fn(|i| u32::from_le_bytes(data[i])))
    }

    fn wide(&mut self) -> Option<u64> {
        Some(u64::from_le_bytes(self.take(8)?.try_into().ok()?))
    }

    fn fits(&self, count: usize, limit: usize, record: usize) -> Option<usize> {
        (count <= limit && count * record <= self.rest.len()).then_some(count)
    }

    fn floats(data: &[u8]) -> Vec<f32> {
        data.as_chunks::<4>()
            .0
            .iter()
            .map(|w| f32::from_le_bytes(*w))
            .collect()
    }
}

#[derive(Default)]
struct Budget {
    steps: usize,
    texture_bytes: u64,
}

impl Budget {
    fn add_texture(&mut self, desc: TextureDesc) -> Option<u64> {
        let (w, h) = (u64::from(desc.width), u64::from(desc.height));
        let texels: u64 = (0..desc.mips)
            .map(|mip| (w >> mip).max(1) * (h >> mip).max(1))
            .sum();
        let bytes = texels * desc.format.bytes_per_texel();
        self.texture_bytes = self.texture_bytes.checked_add(bytes)?;
        (self.texture_bytes <= MAX_TEXTURE_BYTES).then_some(bytes)
    }

    fn add_steps(&mut self, count: usize) -> Option<()> {
        self.steps = self.steps.checked_add(count)?;
        (self.steps <= MAX_TOTAL_STEPS).then_some(())
    }
}

fn read_texture(reader: &mut Reader<'_>, budget: &mut Budget) -> Option<(TextureDesc, u64)> {
    let [width, height, format, mips] = reader.words()?;
    let format = Format::from_u32(format)?;
    let sized = (1..=MAX_SIDE as u32).contains(&width) && (1..=MAX_SIDE as u32).contains(&height);
    let chain = 32 - width.max(height).leading_zeros();
    if !sized || !(1..=chain).contains(&mips) {
        return None;
    }
    let desc = TextureDesc {
        width,
        height,
        format,
        mips,
    };
    let bytes = budget.add_texture(desc)?;
    Some((desc, bytes))
}

fn read_bounds(words: [u32; 4]) -> Option<[f32; 4]> {
    let v = words.map(f32::from_bits);
    let ok = v[0].abs() <= MAX_COORDINATE
        && v[1].abs() <= MAX_COORDINATE
        && (0. ..=MAX_COORDINATE).contains(&v[2])
        && (0. ..=MAX_COORDINATE).contains(&v[3]);
    ok.then_some(v)
}

fn read_steps(
    reader: &mut Reader<'_>,
    count: usize,
    textures: &[TextureDesc],
    images: &[TextureDesc],
    image_format: Option<Format>,
    budget: &mut Budget,
) -> Option<Vec<Step>> {
    budget.add_steps(count)?;
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        let [kind, shader, entry, target_kind, target_index, target_mip] = reader.words()?;
        let (is_compute, slots) = entry_spec(shader, entry)?;
        let (target, written) = match (target_kind, target_index, target_mip) {
            (0, 0, 0) if image_format.is_none() => (Target::Frame, None),
            (1, index, mip) => {
                let desc = textures.get(index as usize)?;
                if mip >= desc.mips {
                    return None;
                }
                (Target::Texture(index as usize, mip), Some(desc.format))
            }
            (2, 0, 0) if image_format.is_some() => (Target::Image, image_format),
            _ => return None,
        };
        let (step_kind, binding_count) = match (kind, is_compute) {
            (0, true) => {
                let [wg_x, wg_y, binding_count] = reader.words()?;
                if written.is_none()
                    || !(1..=MAX_WORKGROUPS).contains(&wg_x)
                    || !(1..=MAX_WORKGROUPS).contains(&wg_y)
                {
                    return None;
                }
                (StepKind::Compute { workgroups: [wg_x, wg_y] }, binding_count)
            }
            (1, false) => {
                let [blend, first, count, has_area, x, y, w, h, binding_count] = reader.words()?;
                let blend = match blend {
                    0 => Blend::Replace,
                    1 => Blend::SourceOver,
                    _ => return None,
                };
                let area = match has_area {
                    0 => None,
                    1 => Some(read_bounds([x, y, w, h])?),
                    _ => return None,
                };
                let drawable = matches!(written, None | Some(Format::Rgba8 | Format::Rgba16F));
                if !drawable
                    || first > 4
                    || !(1..=4).contains(&count)
                    || (written.is_none() && area.is_none())
                {
                    return None;
                }
                (StepKind::Draw { blend, area }, binding_count)
            }
            _ => return None,
        };
        if reader.fits(binding_count as usize, MAX_BINDINGS, 4)? != slots.len() {
            return None;
        }
        let mut bindings = Vec::with_capacity(slots.len());
        for (slot_index, &slot) in slots.iter().enumerate() {
            let binding = match slot {
                Slot::Sampled | Slot::Loaded => match reader.word()? {
                    0 if image_format.is_none() => Binding::Frame,
                    1 => {
                        let index = reader.word()? as usize;
                        let desc = textures.get(index)?;
                        if (slot == Slot::Sampled && desc.format == Format::R32F)
                            || matches!(target, Target::Texture(w, _) if w == index)
                        {
                            return None;
                        }
                        Binding::Texture(index)
                    }
                    2 => {
                        let [index, mip] = reader.words()?;
                        let index = index as usize;
                        let desc = textures.get(index)?;
                        if mip >= desc.mips
                            || (slot == Slot::Sampled && desc.format == Format::R32F)
                            || target == Target::Texture(index, mip)
                        {
                            return None;
                        }
                        Binding::TextureMip(index, mip)
                    }
                    3 => {
                        let img = reader.word()? as usize;
                        let desc = images.get(img)?;
                        if slot == Slot::Sampled && desc.format == Format::R32F {
                            return None;
                        }
                        Binding::Image(img)
                    }
                    _ => return None,
                },
                Slot::Sampler => {
                    if reader.word()? != 4 {
                        return None;
                    }
                    Binding::LinearSampler
                }
                Slot::Uniform(min_len) => {
                    let [tag, len] = reader.words()?;
                    let len = len as usize;
                    if tag != 5 || len < min_len || len > MAX_UNIFORM || !len.is_multiple_of(4) {
                        return None;
                    }
                    let data = reader.take(len * 4)?;
                    let floats = Reader::floats(data);
                    if len > ul::ELEMENT_COUNT && !(0. ..=MAX_ELEMENTS).contains(&floats[ul::ELEMENT_COUNT]) {
                        return None;
                    }
                    if entry == 15 && slot_index == 0 && !(0. ..=MAX_SIGMA).contains(&floats[2]) {
                        return None;
                    }
                    Binding::Uniform(floats)
                }
                Slot::Storage(min_len) => {
                    let [tag, len] = reader.words()?;
                    let len = len as usize;
                    if tag != 6 || len == 0 || len < min_len || len > MAX_STORAGE || !len.is_multiple_of(4) {
                        return None;
                    }
                    let data = reader.take(len * 4)?;
                    let floats = Reader::floats(data);
                    if !(0. ..=MAX_SEGMENTS).contains(&floats[0]) {
                        return None;
                    }
                    Binding::Storage(floats)
                }
                Slot::Output(format) => {
                    if reader.word()? != 7 || written != Some(format) {
                        return None;
                    }
                    Binding::Target
                }
            };
            bindings.push(binding);
        }
        out.push(Step {
            entry,
            target,
            kind: step_kind,
            bindings,
        });
    }
    Some(out)
}

fn decode(bytes: &[u8]) -> Option<Program> {
    if bytes.len() > MAX_BYTES as usize {
        return None;
    }
    let mut reader = Reader { rest: bytes };
    let [magic, x, y, w, h, tex_count, img_count, step_count] = reader.words()?;
    if magic != MAGIC {
        return None;
    }
    let bounds = read_bounds([x, y, w, h])?;
    if !(bounds[2] > 0. && bounds[2] <= MAX_SIDE as f32 && bounds[3] > 0. && bounds[3] <= MAX_SIDE as f32) {
        return None;
    }
    let tex_count = reader.fits(tex_count as usize, MAX_TEXTURES, 16)?;
    let img_count = reader.fits(img_count as usize, MAX_IMAGES, 32)?;
    let step_count = reader.fits(step_count as usize, MAX_STEPS, 40)?;
    let mut budget = Budget::default();
    let mut textures = Vec::with_capacity(tex_count);
    for _ in 0..tex_count {
        textures.push(read_texture(&mut reader, &mut budget)?.0);
    }
    let mut images = Vec::with_capacity(img_count);
    let mut image_descs = Vec::with_capacity(img_count);
    let mut ids = Vec::with_capacity(img_count);
    for _ in 0..img_count {
        let id = reader.wide()?;
        if ids.contains(&id) {
            return None;
        }
        ids.push(id);
        let (desc, tex_bytes) = read_texture(&mut reader, &mut budget)?;
        let content = match reader.word()? {
            0 => {
                let len = reader.word()? as usize;
                if desc.mips != 1 || len as u64 != tex_bytes {
                    return None;
                }
                let (pixels, _) = reader.take(len.next_multiple_of(4))?.split_at(len);
                ImageContent::Pixels(pixels.to_vec())
            }
            1 => {
                let inner_tex_count = reader.word()? as usize;
                let inner_tex_count = reader.fits(inner_tex_count, MAX_TEXTURES, 16)?;
                let mut inner_textures = Vec::with_capacity(inner_tex_count);
                for _ in 0..inner_tex_count {
                    inner_textures.push(read_texture(&mut reader, &mut budget)?.0);
                }
                let inner_step_count = reader.word()? as usize;
                let inner_step_count = reader.fits(inner_step_count, MAX_STEPS, 40)?;
                let inner_steps = read_steps(
                    &mut reader,
                    inner_step_count,
                    &inner_textures,
                    &image_descs,
                    Some(desc.format),
                    &mut budget,
                )?;
                ImageContent::Steps {
                    textures: inner_textures,
                    steps: inner_steps,
                }
            }
            _ => return None,
        };
        image_descs.push(desc);
        images.push(ImageDef { desc, content });
    }
    let steps = read_steps(&mut reader, step_count, &textures, &image_descs, None, &mut budget)?;
    if !reader.rest.is_empty() {
        return None;
    }
    Some(Program {
        bounds,
        textures,
        images,
        steps,
    })
}

fn f16_to_f32(h: u16) -> f32 {
    let sign = u32::from(h & 0x8000) << 16;
    let exp = (h >> 10) & 0x1f;
    let frac = u32::from(h & 0x03ff);
    let bits = if exp == 0 {
        if frac == 0 {
            sign
        } else {
            let shift = frac.leading_zeros() - 21;
            let mant = (frac << shift) & 0x03ff;
            let e = 127 - 14 - shift;
            sign | (e << 23) | (mant << 13)
        }
    } else if exp == 31 {
        sign | 0x7f80_0000 | (frac << 13)
    } else {
        sign | ((u32::from(exp) + 127 - 15) << 23) | (frac << 13)
    };
    f32::from_bits(bits)
}

#[inline]
fn to_u8(v: f32) -> u8 {
    (v.clamp(0., 1.) * 255.).round() as u8
}

enum MipData {
    Rgba8(Vec<u8>),
    Rgba16F(Vec<f32>),
    R32F(Vec<f32>),
    R8(Vec<u8>),
}

struct Mip {
    width: usize,
    height: usize,
    dirty: bool,
    data: MipData,
}

impl Mip {
    fn new(width: usize, height: usize, format: Format) -> Self {
        let len = width * height;
        let data = match format {
            Format::Rgba8 => MipData::Rgba8(vec![0; len * 4]),
            Format::Rgba16F => MipData::Rgba16F(vec![0.; len * 4]),
            Format::R32F => MipData::R32F(vec![0.; len]),
            Format::R8 => MipData::R8(vec![0; len]),
        };
        Self { width, height, dirty: false, data }
    }

    fn empty(width: usize, height: usize, format: Format) -> Self {
        let data = match format {
            Format::Rgba8 => MipData::Rgba8(Vec::new()),
            Format::Rgba16F => MipData::Rgba16F(Vec::new()),
            Format::R32F => MipData::R32F(Vec::new()),
            Format::R8 => MipData::R8(Vec::new()),
        };
        Self { width, height, dirty: false, data }
    }

    fn clear(&mut self) {
        match &mut self.data {
            MipData::Rgba8(b) | MipData::R8(b) => b.fill(0),
            MipData::Rgba16F(f) | MipData::R32F(f) => f.fill(0.),
        }
    }

    fn is_allocated(&self) -> bool {
        match &self.data {
            MipData::Rgba8(b) | MipData::R8(b) => !b.is_empty(),
            MipData::Rgba16F(f) | MipData::R32F(f) => !f.is_empty(),
        }
    }

    fn cap(&self) -> usize {
        match &self.data {
            MipData::Rgba8(b) | MipData::R8(b) => b.capacity(),
            MipData::Rgba16F(f) | MipData::R32F(f) => f.capacity(),
        }
    }

    fn resize_for(&mut self, width: usize, height: usize, need_zero: bool) {
        let len = width * height;
        let elems = match self.format() {
            Format::Rgba8 | Format::Rgba16F => len * 4,
            Format::R32F | Format::R8 => len,
        };
        let same_size = self.width == width && self.height == height && self.is_allocated();
        self.width = width;
        self.height = height;
        if same_size {
            if need_zero && self.dirty {
                self.clear();
                self.dirty = false;
            }
            return;
        }
        match &mut self.data {
            MipData::Rgba8(b) | MipData::R8(b) => {
                if need_zero {
                    b.clear();
                    b.resize(elems, 0);
                    self.dirty = false;
                } else {
                    b.resize(elems, 0);
                    self.dirty = true;
                }
            }
            MipData::Rgba16F(f) | MipData::R32F(f) => {
                if need_zero {
                    f.clear();
                    f.resize(elems, 0.);
                    self.dirty = false;
                } else {
                    f.resize(elems, 0.);
                    self.dirty = true;
                }
            }
        }
    }

    fn format(&self) -> Format {
        match self.data {
            MipData::Rgba8(_) => Format::Rgba8,
            MipData::Rgba16F(_) => Format::Rgba16F,
            MipData::R32F(_) => Format::R32F,
            MipData::R8(_) => Format::R8,
        }
    }

    fn from_bytes(desc: TextureDesc, bytes: &[u8]) -> Self {
        let (width, height) = (desc.width as usize, desc.height as usize);
        let data = match desc.format {
            Format::Rgba8 => MipData::Rgba8(bytes.to_vec()),
            Format::Rgba16F => MipData::Rgba16F(
                bytes
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|&pair| f16_to_f32(u16::from_le_bytes(pair)))
                    .collect(),
            ),
            Format::R32F => MipData::R32F(
                bytes
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|&word| f32::from_le_bytes(word))
                    .collect(),
            ),
            Format::R8 => MipData::R8(bytes.to_vec()),
        };
        Self { width, height, dirty: true, data }
    }

    #[inline(always)]
    fn get_unchecked(&self, x: usize, y: usize) -> [f32; 4] {
        let i = y * self.width + x;
        match &self.data {
            MipData::Rgba8(b) => {
                let p = &b[i * 4..i * 4 + 4];
                [
                    U8_NORM[usize::from(p[0])],
                    U8_NORM[usize::from(p[1])],
                    U8_NORM[usize::from(p[2])],
                    U8_NORM[usize::from(p[3])],
                ]
            }
            MipData::Rgba16F(f) => [f[i * 4], f[i * 4 + 1], f[i * 4 + 2], f[i * 4 + 3]],
            MipData::R32F(f) => [f[i], 0., 0., 1.],
            MipData::R8(b) => [U8_NORM[usize::from(b[i])], 0., 0., 1.],
        }
    }

    #[inline(always)]
    fn load(&self, x: i32, y: i32) -> [f32; 4] {
        if x < 0 || y < 0 || x >= self.width as i32 || y >= self.height as i32 {
            return [0.; 4];
        }
        self.get_unchecked(x as usize, y as usize)
    }

    #[inline(always)]
    fn load_clamped(&self, x: i32, y: i32) -> [f32; 4] {
        let cx = x.clamp(0, self.width as i32 - 1) as usize;
        let cy = y.clamp(0, self.height as i32 - 1) as usize;
        self.get_unchecked(cx, cy)
    }

    #[inline(always)]
    fn sample_linear_at(&self, x0: usize, x1: usize, fx: f32, y0: usize, y1: usize, fy: f32) -> [f32; 4] {
        let r0 = y0 * self.width;
        let r1 = y1 * self.width;
        match &self.data {
            MipData::Rgba8(b) => {
                let px = b.as_chunks::<4>().0;
                let a = px[r0 + x0];
                let b0 = px[r0 + x1];
                let c = px[r1 + x0];
                let d = px[r1 + x1];
                let c00 = [
                    U8_NORM[usize::from(a[0])],
                    U8_NORM[usize::from(a[1])],
                    U8_NORM[usize::from(a[2])],
                    U8_NORM[usize::from(a[3])],
                ];
                let c10 = [
                    U8_NORM[usize::from(b0[0])],
                    U8_NORM[usize::from(b0[1])],
                    U8_NORM[usize::from(b0[2])],
                    U8_NORM[usize::from(b0[3])],
                ];
                let c01 = [
                    U8_NORM[usize::from(c[0])],
                    U8_NORM[usize::from(c[1])],
                    U8_NORM[usize::from(c[2])],
                    U8_NORM[usize::from(c[3])],
                ];
                let c11 = [
                    U8_NORM[usize::from(d[0])],
                    U8_NORM[usize::from(d[1])],
                    U8_NORM[usize::from(d[2])],
                    U8_NORM[usize::from(d[3])],
                ];
                mix4(mix4(c00, c10, fx), mix4(c01, c11, fx), fy)
            }
            MipData::Rgba16F(f) => {
                let px = f.as_chunks::<4>().0;
                mix4(
                    mix4(px[r0 + x0], px[r0 + x1], fx),
                    mix4(px[r1 + x0], px[r1 + x1], fx),
                    fy,
                )
            }
            MipData::R32F(f) => {
                let top = mix(f[r0 + x0], f[r0 + x1], fx);
                let bot = mix(f[r1 + x0], f[r1 + x1], fx);
                [mix(top, bot, fy), 0., 0., 1.]
            }
            MipData::R8(b) => {
                let top = mix(U8_NORM[usize::from(b[r0 + x0])], U8_NORM[usize::from(b[r0 + x1])], fx);
                let bot = mix(U8_NORM[usize::from(b[r1 + x0])], U8_NORM[usize::from(b[r1 + x1])], fx);
                [mix(top, bot, fy), 0., 0., 1.]
            }
        }
    }

    #[inline(always)]
    fn sample_linear(&self, uv: [f32; 2]) -> [f32; 4] {
        let u = uv[0].clamp(0., 1.) * self.width as f32 - 0.5;
        let v = uv[1].clamp(0., 1.) * self.height as f32 - 0.5;
        let ix = u.floor() as i32;
        let iy = v.floor() as i32;
        let fx = u - ix as f32;
        let fy = v - iy as f32;
        let w = self.width as i32 - 1;
        let h = self.height as i32 - 1;
        let x0 = ix.clamp(0, w) as usize;
        let x1 = (ix + 1).clamp(0, w) as usize;
        let y0 = iy.clamp(0, h) as usize;
        let y1 = (iy + 1).clamp(0, h) as usize;
        self.sample_linear_at(x0, x1, fx, y0, y1, fy)
    }

    #[inline(always)]
    fn sample_linear_ch3<const C0: usize, const C1: usize>(&self, uv: [f32; 2]) -> [f32; 3] {
        let u = uv[0].clamp(0., 1.) * self.width as f32 - 0.5;
        let v = uv[1].clamp(0., 1.) * self.height as f32 - 0.5;
        let ix = u.floor() as i32;
        let iy = v.floor() as i32;
        let fx = u - ix as f32;
        let fy = v - iy as f32;
        let w = self.width as i32 - 1;
        let h = self.height as i32 - 1;
        let x0 = ix.clamp(0, w) as usize;
        let x1 = (ix + 1).clamp(0, w) as usize;
        let y0 = iy.clamp(0, h) as usize;
        let y1 = (iy + 1).clamp(0, h) as usize;
        let r0 = y0 * self.width;
        let r1 = y1 * self.width;
        match &self.data {
            MipData::Rgba8(b) => {
                let px = b.as_chunks::<4>().0;
                let a = px[r0 + x0];
                let b0 = px[r0 + x1];
                let c = px[r1 + x0];
                let d = px[r1 + x1];
                let m = |ch: usize| {
                    let t = mix(U8_NORM[usize::from(a[ch])], U8_NORM[usize::from(b0[ch])], fx);
                    let bt = mix(U8_NORM[usize::from(c[ch])], U8_NORM[usize::from(d[ch])], fx);
                    mix(t, bt, fy)
                };
                [m(C0), m(C1), m(3)]
            }
            MipData::Rgba16F(f) => {
                let px = f.as_chunks::<4>().0;
                let a = px[r0 + x0];
                let b0 = px[r0 + x1];
                let c = px[r1 + x0];
                let d = px[r1 + x1];
                let m = |ch: usize| {
                    let t = mix(a[ch], b0[ch], fx);
                    let bt = mix(c[ch], d[ch], fx);
                    mix(t, bt, fy)
                };
                [m(C0), m(C1), m(3)]
            }
            _ => {
                let c = self.sample_linear_at(x0, x1, fx, y0, y1, fy);
                [c[C0], c[C1], c[3]]
            }
        }
    }

    #[inline(always)]
    fn sample_linear_row(&self, ux: f32, y0: usize, y1: usize, fy: f32) -> [f32; 4] {
        let u = ux.clamp(0., 1.) * self.width as f32 - 0.5;
        let ix = u.floor() as i32;
        let fx = u - ix as f32;
        let w = self.width as i32 - 1;
        let x0 = ix.clamp(0, w) as usize;
        let x1 = (ix + 1).clamp(0, w) as usize;
        self.sample_linear_at(x0, x1, fx, y0, y1, fy)
    }

    #[inline(always)]
    fn store(&mut self, x: usize, y: usize, v: [f32; 4]) {
        let i = y * self.width + x;
        match &mut self.data {
            MipData::Rgba8(b) => {
                b[i * 4] = to_u8(v[0]);
                b[i * 4 + 1] = to_u8(v[1]);
                b[i * 4 + 2] = to_u8(v[2]);
                b[i * 4 + 3] = to_u8(v[3]);
            }
            MipData::Rgba16F(f) => {
                f[i * 4] = half_round(v[0]);
                f[i * 4 + 1] = half_round(v[1]);
                f[i * 4 + 2] = half_round(v[2]);
                f[i * 4 + 3] = half_round(v[3]);
            }
            MipData::R32F(f) => f[i] = v[0],
            MipData::R8(b) => b[i] = to_u8(v[0]),
        }
    }
}

struct TextureBuf {
    mips: Vec<Mip>,
}

impl TextureBuf {
    fn lazy(desc: TextureDesc) -> Self {
        let mips = (0..desc.mips)
            .map(|mip| {
                Mip::empty(
                    (desc.width >> mip).max(1) as usize,
                    (desc.height >> mip).max(1) as usize,
                    desc.format,
                )
            })
            .collect();
        Self { mips }
    }

    fn from_bytes(desc: TextureDesc, bytes: &[u8]) -> Self {
        Self {
            mips: vec![Mip::from_bytes(desc, bytes)],
        }
    }

    #[inline(always)]
    fn dims(&self) -> [usize; 2] {
        [self.mips[0].width, self.mips[0].height]
    }

    #[inline(always)]
    fn load(&self, x: i32, y: i32, mip: usize) -> [f32; 4] {
        self.mips[mip].load(x, y)
    }

    #[inline(always)]
    fn resolve_lod(&self, lod: f32) -> (&Mip, Option<(&Mip, f32)>) {
        let count = self.mips.len();
        if count == 1 || lod <= 0. {
            return (&self.mips[0], None);
        }
        let max_mip = (count - 1) as f32;
        let l = lod.clamp(0., max_mip);
        let m0 = l.floor() as usize;
        let m1 = (m0 + 1).min(count - 1);
        let f = l - m0 as f32;
        if f == 0. || m0 == m1 {
            (&self.mips[m0], None)
        } else {
            (&self.mips[m0], Some((&self.mips[m1], f)))
        }
    }

    #[inline(always)]
    fn sample_level(&self, uv: [f32; 2], lod: f32) -> [f32; 4] {
        let (m0, m1) = self.resolve_lod(lod);
        let c0 = m0.sample_linear(uv);
        match m1 {
            None => c0,
            Some((m1, f)) => mix4(c0, m1.sample_linear(uv), f),
        }
    }
}

struct FrameBuf {
    full: [usize; 2],
    origin: [i32; 2],
    width: usize,
    height: usize,
    bgra: Vec<u8>,
}

#[inline(always)]
fn bgra_to_rgba_f32(p: [u8; 4]) -> [f32; 4] {
    [
        U8_NORM[usize::from(p[2])],
        U8_NORM[usize::from(p[1])],
        U8_NORM[usize::from(p[0])],
        U8_NORM[usize::from(p[3])],
    ]
}

#[inline(always)]
fn blend_bgra(old: [u8; 4], v: [f32; 4], blend: Blend) -> [u8; 4] {
    let out = match blend {
        Blend::Replace => v,
        Blend::SourceOver => {
            let s = v.map(|c| c.clamp(0., 1.));
            let inv = 1. - s[3];
            [
                s[0] + U8_NORM[usize::from(old[2])] * inv,
                s[1] + U8_NORM[usize::from(old[1])] * inv,
                s[2] + U8_NORM[usize::from(old[0])] * inv,
                s[3] + U8_NORM[usize::from(old[3])] * inv,
            ]
        }
    };
    [to_u8(out[2]), to_u8(out[1]), to_u8(out[0]), to_u8(out[3])]
}

impl FrameBuf {
    #[inline(always)]
    fn get_clamped(&self, x: i32, y: i32) -> [f32; 4] {
        let lx = x.wrapping_sub(self.origin[0]).clamp(0, self.width as i32 - 1) as usize;
        let ly = y.wrapping_sub(self.origin[1]).clamp(0, self.height as i32 - 1) as usize;
        let i = (ly * self.width + lx) * 4;
        [
            U8_NORM[usize::from(self.bgra[i + 2])],
            U8_NORM[usize::from(self.bgra[i + 1])],
            U8_NORM[usize::from(self.bgra[i])],
            U8_NORM[usize::from(self.bgra[i + 3])],
        ]
    }

    #[inline(always)]
    fn load(&self, x: i32, y: i32) -> [f32; 4] {
        if x < 0 || y < 0 || x >= self.full[0] as i32 || y >= self.full[1] as i32 {
            return [0.; 4];
        }
        let lx = x - self.origin[0];
        let ly = y - self.origin[1];
        if lx < 0 || ly < 0 || lx >= self.width as i32 || ly >= self.height as i32 {
            return [0.; 4];
        }
        let i = (ly as usize * self.width + lx as usize) * 4;
        [
            U8_NORM[usize::from(self.bgra[i + 2])],
            U8_NORM[usize::from(self.bgra[i + 1])],
            U8_NORM[usize::from(self.bgra[i])],
            U8_NORM[usize::from(self.bgra[i + 3])],
        ]
    }

    #[inline(always)]
    fn sample_linear_row(&self, ux: f32, y0: i32, y1: i32, fy: f32) -> [f32; 4] {
        let u = ux.clamp(0., 1.) * self.full[0] as f32 - 0.5;
        let ix = u.floor() as i32;
        let fx = u - ix as f32;
        let w = self.full[0] as i32 - 1;
        let x0 = ix.clamp(0, w);
        let x1 = (ix + 1).clamp(0, w);
        let c00 = self.get_clamped(x0, y0);
        let c10 = self.get_clamped(x1, y0);
        let c01 = self.get_clamped(x0, y1);
        let c11 = self.get_clamped(x1, y1);
        mix4(mix4(c00, c10, fx), mix4(c01, c11, fx), fy)
    }

    #[inline(always)]
    fn sample_linear(&self, uv: [f32; 2]) -> [f32; 4] {
        let v = uv[1].clamp(0., 1.) * self.full[1] as f32 - 0.5;
        let iy = v.floor() as i32;
        let fy = v - iy as f32;
        let h = self.full[1] as i32 - 1;
        let y0 = iy.clamp(0, h);
        let y1 = (iy + 1).clamp(0, h);
        self.sample_linear_row(uv[0], y0, y1, fy)
    }

    #[inline(always)]
    fn sample_linear_ch3<const C0: usize, const C1: usize>(&self, uv: [f32; 2]) -> [f32; 3] {
        let c = self.sample_linear(uv);
        [c[C0], c[C1], c[3]]
    }
}

#[derive(Clone, Copy)]
enum TexRef<'a> {
    Frame(&'a FrameBuf),
    Texture(&'a TextureBuf),
    Mip(&'a Mip),
}

impl TexRef<'_> {
    #[inline(always)]
    fn dims(self) -> [usize; 2] {
        match self {
            Self::Frame(f) => f.full,
            Self::Texture(t) => t.dims(),
            Self::Mip(m) => [m.width, m.height],
        }
    }

    #[inline(always)]
    fn load(self, x: i32, y: i32) -> [f32; 4] {
        match self {
            Self::Frame(f) => f.load(x, y),
            Self::Texture(t) => t.load(x, y, 0),
            Self::Mip(m) => m.load(x, y),
        }
    }

    #[inline(always)]
    fn load_clamped(self, x: i32, y: i32) -> [f32; 4] {
        match self {
            Self::Frame(f) => f.get_clamped(
                x.clamp(0, f.full[0] as i32 - 1),
                y.clamp(0, f.full[1] as i32 - 1),
            ),
            Self::Texture(t) => t.mips[0].load_clamped(x, y),
            Self::Mip(m) => m.load_clamped(x, y),
        }
    }

    #[inline(always)]
    fn sample_level(self, uv: [f32; 2], lod: f32) -> [f32; 4] {
        match self {
            Self::Frame(f) => f.sample_linear(uv),
            Self::Texture(t) => t.sample_level(uv, lod),
            Self::Mip(m) => m.sample_linear(uv),
        }
    }
}

#[inline]
fn saturate(x: f32) -> f32 {
    x.clamp(0., 1.)
}

#[inline]
fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

#[inline]
fn mix2(a: [f32; 2], b: [f32; 2], t: f32) -> [f32; 2] {
    [mix(a[0], b[0], t), mix(a[1], b[1], t)]
}

#[inline]
fn mix3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [mix(a[0], b[0], t), mix(a[1], b[1], t), mix(a[2], b[2], t)]
}

#[inline]
fn mix4(a: [f32; 4], b: [f32; 4], t: f32) -> [f32; 4] {
    [
        mix(a[0], b[0], t),
        mix(a[1], b[1], t),
        mix(a[2], b[2], t),
        mix(a[3], b[3], t),
    ]
}

#[inline]
fn add4(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2], a[3] + b[3]]
}

#[inline]
fn scale4(a: [f32; 4], s: f32) -> [f32; 4] {
    [a[0] * s, a[1] * s, a[2] * s, a[3] * s]
}

#[inline]
fn dot2(a: [f32; 2], b: [f32; 2]) -> f32 {
    a[0] * b[0] + a[1] * b[1]
}

#[inline]
fn dot3(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

#[inline]
fn unit(x: [f32; 2]) -> [f32; 2] {
    let l = dot2(x, x);
    if l > 0. {
        let inv = 1. / l.max(1e-30).sqrt();
        [x[0] * inv, x[1] * inv]
    } else {
        [0., 0.]
    }
}

#[inline]
fn ramp(x: f32, a: f32, b: f32) -> f32 {
    if a == b {
        0.
    } else {
        saturate(x * (1. / (b - a)) - a / (b - a))
    }
}

#[inline(always)]
fn supercircle_sdf(q: [f32; 2], h: [f32; 2], r: f32, s: [f32; 2]) -> [f32; 3] {
    let ra = r.abs();
    let big_r = ra * 1.528665;
    let pad = mix(big_r, ra, s[0].max(s[1]));
    let e = [pad + (q[0] - h[0]), pad + (q[1] - h[1])];
    let g = if e[0] > 0. || e[1] > 0. {
        let ex = e[0].max(0.);
        let ey = e[1].max(0.);
        let n = unit([ex, ey]);
        if n[0] + n[1] > 0. {
            n
        } else if e[0] > e[1] {
            [1., 0.]
        } else {
            [0., 1.]
        }
    } else if e[0] > e[1] {
        [1., 0.]
    } else {
        [0., 1.]
    };
    if big_r == 0. {
        return [e[0].max(e[1]).min(0.), g[0], g[1]];
    }
    let u0 = ((q[0] - h[0] + big_r) / big_r).max(0.);
    let u1 = ((q[1] - h[1] + big_r) / big_r).max(0.);
    let m = if u0 == 0. && u1 == 0. {
        let b = 0.34583443_f32;
        mix(mix(0., b, s[0]), mix(0., b, s[1]), 1.) - 1.
    } else if u1 == 0. && u0 < 1e18 {
        let a = (u0 + 1.) - 1.;
        let w2 = (u0 * 1.528665 - 0.528665).max(0.);
        let b = w2 * 0.65416557 + 0.34583443;
        mix(mix(a, b, s[0]), mix(a, b, s[1]), 1.) - 1.
    } else if u0 == 0. && u1 < 1e18 {
        let a = (u1 + 1.) - 1.;
        let w2 = (u1 * 1.528665 - 0.528665).max(0.);
        let b = w2 * 0.65416557 + 0.34583443;
        mix(mix(a, b, s[0]), mix(a, b, s[1]), 0.) - 1.
    } else {
        let u = [u0, u1];
        let big_l = dot2(u, u).sqrt();
        let mx = u[0].max(u[1]);
        let t = if mx == 0. {
            0.
        } else {
            saturate(u[0].min(u[1]) / mx.max(1e-30))
        };
        let poly = (((3.15601 - t * 0.926054) * t - 3.64122) * t + 1.26803) * t + 0.268531;
        let a = (big_l + 1.) - 1. / (1. - ((t * t) * saturate(big_l)) * poly);
        let w2 = [
            (u[0] * 1.528665 - 0.528665).max(0.),
            (u[1] * 1.528665 - 0.528665).max(0.),
        ];
        let b = dot2(w2, w2).sqrt() * 0.65416557 + 0.34583443;
        let sg = if u[1] > u[0] { 1. } else { -1. };
        let wb = saturate((0.5 - sg) + sg * t);
        mix(mix(a, b, s[0]), mix(a, b, s[1]), wb) - 1.
    };
    [e[0].max(e[1]).min(0.) + big_r * m, g[0], g[1]]
}

#[inline]
fn signs(q: [f32; 2]) -> [f32; 2] {
    [
        if q[0] >= 0. { 1. } else { -1. },
        if q[1] >= 0. { 1. } else { -1. },
    ]
}

#[inline]
fn sdf_finish(d: f32, g: [f32; 2], q: [f32; 2], arg: [f32; 4], tr: [f32; 4]) -> [f32; 4] {
    let ne = unit([q[0], (arg[0] * q[1]) / arg[1]]);
    let n = unit(mix2(g, ne, arg[3]));
    [d, tr[0] * n[0] + tr[1] * n[1], tr[2] * n[0] + tr[3] * n[1], 1.]
}

#[inline]
fn u2(u: &[f32], i: usize) -> [f32; 2] {
    [u[i], u[i + 1]]
}

#[inline]
fn u4(u: &[f32], i: usize) -> [f32; 4] {
    [u[i], u[i + 1], u[i + 2], u[i + 3]]
}

#[inline]
fn sdf_union(a: [f32; 4], b: [f32; 4], k0: f32) -> [f32; 4] {
    let k = k0 * saturate(0.5 - 0.5 * (a[1] * b[1] + a[2] * b[2]));
    if k <= 0. {
        return if a[0] <= b[0] { a } else { b };
    }
    let t = saturate((b[0] - a[0]) * 0.5 / k + 0.5);
    [
        mix(b[0], a[0], t) - k * t * (1. - t),
        mix(b[1], a[1], t),
        mix(b[2], a[2], t),
        1.,
    ]
}

#[derive(Clone, Copy)]
struct SdfElem {
    center: [f32; 2],
    stretch: [f32; 2],
    arg: [f32; 4],
    arg2: [f32; 4],
    mode_plain: i32,
    mode_rounded: i32,
}

struct SdfCtx {
    is_tex: bool,
    q: [f32; 4],
    cov_lo: [f32; 2],
    cov_hi: [f32; 2],
    inv_q: [f32; 2],
    xform: [f32; 4],
    tr: [f32; 4],
    smoothness: f32,
    count: usize,
    elems: [SdfElem; 16],
}

impl SdfCtx {
    fn new(u: &[f32], sdf: TexRef<'_>, q: [f32; 4]) -> Self {
        let dims = sdf.dims();
        let is_tex = dims[0] > 1;
        let px = if is_tex {
            [q[2] / dims[0] as f32, q[3] / dims[1] as f32]
        } else {
            [0., 0.]
        };
        let count = (u[ul::ELEMENT_COUNT] as usize).clamp(1, 16);
        let tr = u4(u, ul::SDF_TR);
        let mut elems = [SdfElem {
            center: [0.; 2],
            stretch: [0.; 2],
            arg: [0.; 4],
            arg2: [0.; 4],
            mode_plain: 0,
            mode_rounded: 4,
        }; 16];
        if !is_tex {
            for (i, slot) in elems.iter_mut().take(count).enumerate() {
                let b = ul::ELEMENTS + i * ul::ELEMENT_STRIDE;
                let arg = u4(u, b + 4);
                let mode = arg[2] as i32;
                *slot = SdfElem {
                    center: u2(u, b),
                    stretch: u2(u, b + 2),
                    arg,
                    arg2: u4(u, b + 8),
                    mode_plain: mode,
                    mode_rounded: mode.wrapping_abs() | 4,
                };
            }
        }
        Self {
            is_tex,
            q,
            cov_lo: [q[0] + px[0], q[1] + px[1]],
            cov_hi: [q[0] + q[2] - px[0], q[1] + q[3] - px[1]],
            inv_q: [q[2], q[3]],
            xform: u4(u, ul::SHAPE_XFORM),
            tr,
            smoothness: u[ul::SMOOTHNESS],
            count,
            elems,
        }
    }

    #[inline(always)]
    fn covered(&self, pt: [f32; 2]) -> bool {
        pt[0] >= self.cov_lo[0]
            && pt[1] >= self.cov_lo[1]
            && pt[0] < self.cov_hi[0]
            && pt[1] < self.cov_hi[1]
    }

    #[inline(always)]
    fn eval_elem(&self, elem: &SdfElem, pt: [f32; 2], rounded: bool) -> [f32; 4] {
        let diff = [pt[0] - elem.center[0], pt[1] - elem.center[1]];
        let mode = if rounded { elem.mode_rounded } else { elem.mode_plain };
        if elem.stretch[0] <= 0. {
            return shape_sdf_elem(diff, elem.arg, elem.arg2, mode, self.tr);
        }
        let shape = shape_sdf_elem(
            [diff[0] / elem.stretch[0], diff[1] / elem.stretch[1]],
            elem.arg,
            elem.arg2,
            mode,
            self.tr,
        );
        let normal = [shape[1] / elem.stretch[0], shape[2] / elem.stretch[1]];
        let size = dot2(normal, normal).sqrt();
        if size < 0.25 {
            return shape;
        }
        [shape[0] / size, normal[0] / size, normal[1] / size, 1.]
    }

    #[inline(always)]
    fn eval(&self, sdf: TexRef<'_>, point: [f32; 2], rounded: bool) -> [f32; 4] {
        if self.is_tex {
            let uv = [
                (point[0] - self.q[0]) / self.inv_q[0],
                1. - (point[1] - self.q[1]) / self.inv_q[1],
            ];
            return sdf.sample_level(uv, 0.);
        }
        let pt = if self.xform[2] > 0. {
            [
                self.xform[0] + (point[0] - self.xform[0]) / self.xform[2],
                self.xform[1] + (point[1] - self.xform[1]) / self.xform[3],
            ]
        } else {
            point
        };
        let mut f = self.eval_elem(&self.elems[0], pt, rounded);
        for i in 1..self.count {
            f = sdf_union(f, self.eval_elem(&self.elems[i], pt, rounded), self.smoothness);
        }
        f
    }
}

#[inline(always)]
fn shape_sdf_elem(q: [f32; 2], arg: [f32; 4], arg2: [f32; 4], mode: i32, tr: [f32; 4]) -> [f32; 4] {
    let sg = signs(q);
    if mode < 4 {
        let e = [q[0].abs() - arg[0], q[1].abs() - arg[1]];
        let ax = if e[0] > e[1] { [1., 0.] } else { [0., 1.] };
        return sdf_finish(e[0].max(e[1]), [ax[0] * sg[0], ax[1] * sg[1]], q, arg, tr);
    }
    let r = supercircle_sdf([q[0].abs(), q[1].abs()], [arg[0], arg[1]], arg2[2], [arg2[0], arg2[1]]);
    sdf_finish(r[0], [r[1] * sg[0], r[2] * sg[1]], q, arg, tr)
}

#[inline]
fn lod(r: f32) -> f32 {
    let rr = if r < 2. { r * 0.5 + 1. } else { r };
    rr.log2().max(0.)
}

#[inline]
fn bevel(amount: f32, inv_height: f32, x: f32) -> f32 {
    let h = saturate(inv_height * x);
    amount - saturate(((2. - h) * h).sqrt()) * amount
}

#[inline]
fn gauss_cdf(x: f32, k: f32) -> f32 {
    let t = saturate(x * k + 0.5) * 4. - 2.;
    let t2 = t * t;
    let q = (((0.0029544830322265625 * t2 - 0.034454345703125) * t2 + 0.168212890625) * t2)
        - 0.560546875;
    q * t + 0.5
}

#[inline]
fn flush3(x: [f32; 3]) -> [f32; 3] {
    [
        if x[0].abs() < EPS { 0. } else { x[0] },
        if x[1].abs() < EPS { 0. } else { x[1] },
        if x[2].abs() < EPS { 0. } else { x[2] },
    ]
}

#[inline]
fn unpremul(c: [f32; 4]) -> [f32; 3] {
    let d = c[3].max(EPS);
    flush3([c[0] / d, c[1] / d, c[2] / d])
}

struct FastPow {
    exponent: f64,
    scales: [f64; 16],
    places: [(f64, f64); 32],
    series: [f64; 5],
}

impl FastPow {
    fn new(exponent: f64) -> Self {
        let mut series = [exponent; 5];
        for i in 1..5 {
            series[i] = series[i - 1] * (exponent - i as f64) / (i + 1) as f64;
        }
        Self {
            exponent,
            scales: std::array::from_fn(|h| (-(h as f64) * exponent).exp2()),
            places: std::array::from_fn(|i| {
                let mid = 1. + (i as f64 + 0.5) / 32.;
                (1. / mid, mid.powf(exponent))
            }),
            series,
        }
    }

    #[inline(always)]
    fn of(&self, value: f32) -> f32 {
        let v = f64::from(value);
        let bits = v.to_bits();
        let exp = 1023_u64.wrapping_sub(bits >> 52) as usize;
        if let Some(&scale) = self.scales.get(exp) {
            let (inv, pow) = self.places[(bits >> 47) as usize & 31];
            let part = f64::from_bits((bits << 12 >> 12) | (1023 << 52)) * inv - 1.;
            let mut sum = 0.0;
            for &factor in self.series.iter().rev() {
                sum = (sum + factor) * part;
            }
            return (scale * pow * (1. + sum)) as f32;
        }
        value.powf(self.exponent as f32)
    }
}

fn srgb_powers() -> &'static (FastPow, FastPow) {
    static POWERS: OnceLock<(FastPow, FastPow)> = OnceLock::new();
    POWERS.get_or_init(|| (FastPow::new(2.4), FastPow::new(1. / 2.4)))
}

#[inline(always)]
fn lin_ch_with(pow: &FastPow, c: f32) -> f32 {
    let a = c.abs();
    if a <= 0.04045 {
        c / 12.92
    } else {
        pow.of((a + 0.055) / 1.055) * c.signum()
    }
}

#[inline(always)]
fn enc_ch_with(pow: &FastPow, c: f32) -> f32 {
    let a = c.abs();
    if a <= 0.0031308 {
        c * 12.92
    } else {
        c.signum() * (1.055 * pow.of(a) - 0.055)
    }
}

#[inline(always)]
fn lin4p_with(is_linear: bool, pow: &FastPow, t: [f32; 4]) -> [f32; 4] {
    if !is_linear {
        return t;
    }
    if t[3] == 1. {
        return [
            lin_ch_with(pow, t[0]),
            lin_ch_with(pow, t[1]),
            lin_ch_with(pow, t[2]),
            1.,
        ];
    }
    let a = t[3].max(1e-6);
    [
        lin_ch_with(pow, t[0] / a) * t[3],
        lin_ch_with(pow, t[1] / a) * t[3],
        lin_ch_with(pow, t[2] / a) * t[3],
        t[3],
    ]
}

#[inline(always)]
fn lin3p_with(is_linear: bool, pow: &FastPow, t: [f32; 3]) -> [f32; 3] {
    if !is_linear {
        return t;
    }
    if t[2] == 1. {
        return [lin_ch_with(pow, t[0]), lin_ch_with(pow, t[1]), 1.];
    }
    let a = t[2].max(1e-6);
    [
        lin_ch_with(pow, t[0] / a) * t[2],
        lin_ch_with(pow, t[1] / a) * t[2],
        t[2],
    ]
}

#[inline(always)]
fn enc4p_with(is_linear: bool, pow: &FastPow, t: [f32; 4]) -> [f32; 4] {
    if !is_linear {
        return t;
    }
    if t[3] == 1. {
        return [
            enc_ch_with(pow, t[0]),
            enc_ch_with(pow, t[1]),
            enc_ch_with(pow, t[2]),
            1.,
        ];
    }
    let a = t[3].max(1e-6);
    [
        enc_ch_with(pow, t[0] / a) * t[3],
        enc_ch_with(pow, t[1] / a) * t[3],
        enc_ch_with(pow, t[2] / a) * t[3],
        t[3],
    ]
}

#[inline]
fn linear_light(u: &[f32]) -> bool {
    u[ul::BLUR_FILL_LIGHTEN_OPACITY] > u[ul::BLUR_FILL_DARKEN_OPACITY]
}

#[inline(always)]
fn sample_resolved(
    is_linear: bool,
    to_lin: &FastPow,
    m0: &Mip,
    m1: Option<(&Mip, f32)>,
    uv: [f32; 2],
) -> [f32; 4] {
    let c0 = m0.sample_linear(uv);
    let raw = match m1 {
        None => c0,
        Some((m1, f)) => mix4(c0, m1.sample_linear(uv), f),
    };
    lin4p_with(is_linear, to_lin, raw)
}

fn pool_acquire(
    pool: &mut Vec<Mip>,
    width: usize,
    height: usize,
    format: Format,
    need_zero: bool,
) -> Mip {
    if let Some(pos) = pool
        .iter()
        .position(|m| m.width == width && m.height == height && m.format() == format)
    {
        let mut m = pool.swap_remove(pos);
        if need_zero && m.dirty {
            m.clear();
            m.dirty = false;
        }
        return m;
    }
    let needed = width * height
        * match format {
            Format::Rgba8 | Format::Rgba16F => 4,
            Format::R32F | Format::R8 => 1,
        };
    let mut best: Option<(usize, usize)> = None;
    for (i, m) in pool.iter().enumerate() {
        if m.format() == format {
            let c = m.cap();
            if c >= needed && c <= needed.saturating_mul(2).max(4096) && best.is_none_or(|(_, bc)| c < bc) {
                best = Some((i, c));
            }
        }
    }
    if let Some((pos, _)) = best {
        let mut m = pool.swap_remove(pos);
        m.resize_for(width, height, need_zero);
        return m;
    }
    Mip::new(width, height, format)
}

fn ensure_mip(mip: &mut Mip, pool: &mut Vec<Mip>, need_zero: bool) {
    if !mip.is_allocated() {
        *mip = pool_acquire(pool, mip.width, mip.height, mip.format(), need_zero);
    }
}

fn ensure_step_inputs(step: &Step, textures: &mut [TextureBuf], pool: &mut Vec<Mip>) {
    for binding in &step.bindings {
        match *binding {
            Binding::Texture(i) => {
                if let Some(tex) = textures.get_mut(i) {
                    for mip in &mut tex.mips {
                        ensure_mip(mip, pool, true);
                    }
                }
            }
            Binding::TextureMip(i, m) => {
                if let Some(mip) = textures.get_mut(i).and_then(|t| t.mips.get_mut(m as usize)) {
                    ensure_mip(mip, pool, true);
                }
            }
            _ => {}
        }
    }
}

fn compute_last_uses(steps: &[Step], tex_count: usize) -> Vec<Option<usize>> {
    let mut last = vec![None; tex_count];
    for (idx, step) in steps.iter().enumerate() {
        if let Target::Texture(i, _) = step.target
            && let Some(slot) = last.get_mut(i)
        {
            *slot = Some(idx);
        }
        for binding in &step.bindings {
            match *binding {
                Binding::Texture(i) | Binding::TextureMip(i, _) => {
                    if let Some(slot) = last.get_mut(i) {
                        *slot = Some(idx);
                    }
                }
                _ => {}
            }
        }
    }
    last
}

fn release_texture(tex: &mut TextureBuf, pool: &mut Vec<Mip>) {
    for mip in &mut tex.mips {
        if mip.is_allocated() {
            let empty = Mip::empty(mip.width, mip.height, mip.format());
            let mut freed = std::mem::replace(mip, empty);
            freed.dirty = true;
            pool.push(freed);
        }
    }
}

#[inline(always)]
fn sample_rgba8_ch3<const C0: usize, const C1: usize>(
    px: &[[u8; 4]],
    w: usize,
    h: usize,
    uv: [f32; 2],
) -> [f32; 3] {
    let u = uv[0].clamp(0., 1.) * w as f32 - 0.5;
    let v = uv[1].clamp(0., 1.) * h as f32 - 0.5;
    let ix = u.floor() as i32;
    let iy = v.floor() as i32;
    let fx = u - ix as f32;
    let fy = v - iy as f32;
    let wm = w as i32 - 1;
    let hm = h as i32 - 1;
    let x0 = ix.clamp(0, wm) as usize;
    let x1 = (ix + 1).clamp(0, wm) as usize;
    let y0 = iy.clamp(0, hm) as usize;
    let y1 = (iy + 1).clamp(0, hm) as usize;
    let r0 = y0 * w;
    let r1 = y1 * w;
    let a = px[r0 + x0];
    let b = px[r0 + x1];
    let c = px[r1 + x0];
    let d = px[r1 + x1];
    let c0 = mix(
        mix(U8_NORM[usize::from(a[C0])], U8_NORM[usize::from(b[C0])], fx),
        mix(U8_NORM[usize::from(c[C0])], U8_NORM[usize::from(d[C0])], fx),
        fy,
    );
    let c1 = mix(
        mix(U8_NORM[usize::from(a[C1])], U8_NORM[usize::from(b[C1])], fx),
        mix(U8_NORM[usize::from(c[C1])], U8_NORM[usize::from(d[C1])], fx),
        fy,
    );
    let alpha = if (a[3] & b[3] & c[3] & d[3]) == 255 {
        1.
    } else {
        mix(
            mix(U8_NORM[usize::from(a[3])], U8_NORM[usize::from(b[3])], fx),
            mix(U8_NORM[usize::from(c[3])], U8_NORM[usize::from(d[3])], fx),
            fy,
        )
    };
    [c0, c1, alpha]
}

#[inline(always)]
fn sample_rgba16f_ch3<const C0: usize, const C1: usize>(
    px: &[[f32; 4]],
    w: usize,
    h: usize,
    uv: [f32; 2],
) -> [f32; 3] {
    let u = uv[0].clamp(0., 1.) * w as f32 - 0.5;
    let v = uv[1].clamp(0., 1.) * h as f32 - 0.5;
    let ix = u.floor() as i32;
    let iy = v.floor() as i32;
    let fx = u - ix as f32;
    let fy = v - iy as f32;
    let wm = w as i32 - 1;
    let hm = h as i32 - 1;
    let x0 = ix.clamp(0, wm) as usize;
    let x1 = (ix + 1).clamp(0, wm) as usize;
    let y0 = iy.clamp(0, hm) as usize;
    let y1 = (iy + 1).clamp(0, hm) as usize;
    let r0 = y0 * w;
    let r1 = y1 * w;
    let a = px[r0 + x0];
    let b = px[r0 + x1];
    let c = px[r1 + x0];
    let d = px[r1 + x1];
    [
        mix(mix(a[C0], b[C0], fx), mix(c[C0], d[C0], fx), fy),
        mix(mix(a[C1], b[C1], fx), mix(c[C1], d[C1], fx), fy),
        mix(mix(a[3], b[3], fx), mix(c[3], d[3], fx), fy),
    ]
}

// Inlined into every arm of `aberrate_fast`, this kept rustc 1.96 compiling for x86_64-apple-darwin for over 20 minutes.
#[inline(never)]
fn aberrate_loops<const LINEAR: bool>(
    to_lin: &FastPow,
    uv: [f32; 2],
    off: [f32; 2],
    o: [f32; 2],
    mut s01: impl FnMut([f32; 2]) -> [f32; 3],
    mut s12: impl FnMut([f32; 2]) -> [f32; 3],
) -> [f32; 4] {
    let mut acc = [0.0f32; 4];
    let zero_o = o[0] == 0. && o[1] == 0.;
    let mut w = 1.0f32;
    for _ in 0..3 {
        let p = [w * off[0] + uv[0], w * off[1] + uv[1]];
        let s = if zero_o {
            lin3p_with(LINEAR, to_lin, s01(p))
        } else {
            let a = lin3p_with(LINEAR, to_lin, s01([p[0] + o[0], p[1] + o[1]]));
            let b = lin3p_with(LINEAR, to_lin, s01([p[0] + o[0], p[1] - o[1]]));
            let c = lin3p_with(LINEAR, to_lin, s01([p[0] - o[0], p[1] + o[1]]));
            let d = lin3p_with(LINEAR, to_lin, s01([p[0] - o[0], p[1] - o[1]]));
            [
                (((b[0] + a[0]) + c[0]) + d[0]) * 0.25,
                (((b[1] + a[1]) + c[1]) + d[1]) * 0.25,
                (((b[2] + a[2]) + c[2]) + d[2]) * 0.25,
            ]
        };
        let denom = s[2].max(EPS);
        let q0 = if s[0].abs() < EPS { 0. } else { s[0] } / denom;
        let q1 = if s[1].abs() < EPS { 0. } else { s[1] } / denom;
        acc[0] += w * q0;
        acc[1] += (1. - w) * q1;
        acc[3] += s[2];
        w -= 0.33333334;
    }
    w = 0.0;
    for _ in 0..4 {
        let p = [uv[0] - w * off[0], uv[1] - w * off[1]];
        let s = if zero_o {
            lin3p_with(LINEAR, to_lin, s12(p))
        } else {
            let a = lin3p_with(LINEAR, to_lin, s12([p[0] + o[0], p[1] + o[1]]));
            let b = lin3p_with(LINEAR, to_lin, s12([p[0] + o[0], p[1] - o[1]]));
            let c = lin3p_with(LINEAR, to_lin, s12([p[0] - o[0], p[1] + o[1]]));
            let d = lin3p_with(LINEAR, to_lin, s12([p[0] - o[0], p[1] - o[1]]));
            [
                (((b[0] + a[0]) + c[0]) + d[0]) * 0.25,
                (((b[1] + a[1]) + c[1]) + d[1]) * 0.25,
                (((b[2] + a[2]) + c[2]) + d[2]) * 0.25,
            ]
        };
        let denom = s[2].max(EPS);
        let q0 = if s[0].abs() < EPS { 0. } else { s[0] } / denom;
        let q1 = if s[1].abs() < EPS { 0. } else { s[1] } / denom;
        acc[1] += (1. - w) * q0;
        acc[2] += w * q1;
        acc[3] += s[2];
        w += 0.33333334;
    }
    let a = acc[3] * 0.14285715;
    let rgb = [acc[0] * 0.5, acc[1] * 0.333_251_95, acc[2] * 0.5];
    [rgb[0] * a, rgb[1] * a, rgb[2], a * a]
}

fn aberrate_fast<const LINEAR: bool>(
    to_lin: &FastPow,
    tex: TexRef<'_>,
    uv: [f32; 2],
    off: [f32; 2],
    l: f32,
    texel4: [f32; 2],
) -> [f32; 4] {
    let o = [l * texel4[0], l * texel4[1]];
    if off[0] == 0. && off[1] == 0. {
        let s = match tex {
            TexRef::Texture(t) => {
                let (m0, m1) = t.resolve_lod(l);
                if o[0] == 0. && o[1] == 0. {
                    sample_resolved(LINEAR, to_lin, m0, m1, uv)
                } else {
                    let a = sample_resolved(LINEAR, to_lin, m0, m1, [uv[0] + o[0], uv[1] + o[1]]);
                    let b = sample_resolved(LINEAR, to_lin, m0, m1, [uv[0] + o[0], uv[1] - o[1]]);
                    let c = sample_resolved(LINEAR, to_lin, m0, m1, [uv[0] - o[0], uv[1] + o[1]]);
                    let d = sample_resolved(LINEAR, to_lin, m0, m1, [uv[0] - o[0], uv[1] - o[1]]);
                    scale4(add4(add4(add4(b, a), c), d), 0.25)
                }
            }
            TexRef::Mip(m) => {
                if o[0] == 0. && o[1] == 0. {
                    sample_resolved(LINEAR, to_lin, m, None, uv)
                } else {
                    let a = sample_resolved(LINEAR, to_lin, m, None, [uv[0] + o[0], uv[1] + o[1]]);
                    let b = sample_resolved(LINEAR, to_lin, m, None, [uv[0] + o[0], uv[1] - o[1]]);
                    let c = sample_resolved(LINEAR, to_lin, m, None, [uv[0] - o[0], uv[1] + o[1]]);
                    let d = sample_resolved(LINEAR, to_lin, m, None, [uv[0] - o[0], uv[1] - o[1]]);
                    scale4(add4(add4(add4(b, a), c), d), 0.25)
                }
            }
            TexRef::Frame(_) => {
                if o[0] == 0. && o[1] == 0. {
                    sample_glass_fast(LINEAR, to_lin, tex, uv, l)
                } else {
                    let a = sample_glass_fast(LINEAR, to_lin, tex, [uv[0] + o[0], uv[1] + o[1]], l);
                    let b = sample_glass_fast(LINEAR, to_lin, tex, [uv[0] + o[0], uv[1] - o[1]], l);
                    let c = sample_glass_fast(LINEAR, to_lin, tex, [uv[0] - o[0], uv[1] + o[1]], l);
                    let d = sample_glass_fast(LINEAR, to_lin, tex, [uv[0] - o[0], uv[1] - o[1]], l);
                    scale4(add4(add4(add4(b, a), c), d), 0.25)
                }
            }
        };
        let denom = s[3].max(EPS);
        let qr = if s[0].abs() < EPS { 0. } else { s[0] } / denom;
        let qg = if s[1].abs() < EPS { 0. } else { s[1] } / denom;
        let qb = if s[2].abs() < EPS { 0. } else { s[2] } / denom;
        let a = (s[3] * 7.) * 0.14285715;
        let rgb = [qr, qg * 0.999_755_86, qb];
        return [rgb[0] * a, rgb[1] * a, rgb[2], a * a];
    }
    match tex {
        TexRef::Texture(t) => {
            let (m0, m1) = t.resolve_lod(l);
            match (&m0.data, m1) {
                (MipData::Rgba8(b0), None) => {
                    let p0 = b0.as_chunks::<4>().0;
                    let (w0, h0) = (m0.width, m0.height);
                    aberrate_loops::<LINEAR>(
                        to_lin,
                        uv,
                        off,
                        o,
                        |p| sample_rgba8_ch3::<0, 1>(p0, w0, h0, p),
                        |p| sample_rgba8_ch3::<1, 2>(p0, w0, h0, p),
                    )
                }
                (MipData::Rgba8(b0), Some((m1, f))) => {
                    if let MipData::Rgba8(b1) = &m1.data {
                        let p0 = b0.as_chunks::<4>().0;
                        let p1 = b1.as_chunks::<4>().0;
                        let (w0, h0, w1, h1) = (m0.width, m0.height, m1.width, m1.height);
                        aberrate_loops::<LINEAR>(
                            to_lin,
                            uv,
                            off,
                            o,
                            |p| mix3(sample_rgba8_ch3::<0, 1>(p0, w0, h0, p), sample_rgba8_ch3::<0, 1>(p1, w1, h1, p), f),
                            |p| mix3(sample_rgba8_ch3::<1, 2>(p0, w0, h0, p), sample_rgba8_ch3::<1, 2>(p1, w1, h1, p), f),
                        )
                    } else {
                        aberrate_loops::<LINEAR>(
                            to_lin,
                            uv,
                            off,
                            o,
                            |p| mix3(m0.sample_linear_ch3::<0, 1>(p), m1.sample_linear_ch3::<0, 1>(p), f),
                            |p| mix3(m0.sample_linear_ch3::<1, 2>(p), m1.sample_linear_ch3::<1, 2>(p), f),
                        )
                    }
                }
                (MipData::Rgba16F(f0), None) => {
                    let p0 = f0.as_chunks::<4>().0;
                    let (w0, h0) = (m0.width, m0.height);
                    aberrate_loops::<LINEAR>(
                        to_lin,
                        uv,
                        off,
                        o,
                        |p| sample_rgba16f_ch3::<0, 1>(p0, w0, h0, p),
                        |p| sample_rgba16f_ch3::<1, 2>(p0, w0, h0, p),
                    )
                }
                (MipData::Rgba16F(f0), Some((m1, f))) => {
                    if let MipData::Rgba16F(f1) = &m1.data {
                        let p0 = f0.as_chunks::<4>().0;
                        let p1 = f1.as_chunks::<4>().0;
                        let (w0, h0, w1, h1) = (m0.width, m0.height, m1.width, m1.height);
                        aberrate_loops::<LINEAR>(
                            to_lin,
                            uv,
                            off,
                            o,
                            |p| mix3(sample_rgba16f_ch3::<0, 1>(p0, w0, h0, p), sample_rgba16f_ch3::<0, 1>(p1, w1, h1, p), f),
                            |p| mix3(sample_rgba16f_ch3::<1, 2>(p0, w0, h0, p), sample_rgba16f_ch3::<1, 2>(p1, w1, h1, p), f),
                        )
                    } else {
                        aberrate_loops::<LINEAR>(
                            to_lin,
                            uv,
                            off,
                            o,
                            |p| mix3(m0.sample_linear_ch3::<0, 1>(p), m1.sample_linear_ch3::<0, 1>(p), f),
                            |p| mix3(m0.sample_linear_ch3::<1, 2>(p), m1.sample_linear_ch3::<1, 2>(p), f),
                        )
                    }
                }
                (_, None) => aberrate_loops::<LINEAR>(
                    to_lin,
                    uv,
                    off,
                    o,
                    |p| m0.sample_linear_ch3::<0, 1>(p),
                    |p| m0.sample_linear_ch3::<1, 2>(p),
                ),
                (_, Some((m1, f))) => aberrate_loops::<LINEAR>(
                    to_lin,
                    uv,
                    off,
                    o,
                    |p| mix3(m0.sample_linear_ch3::<0, 1>(p), m1.sample_linear_ch3::<0, 1>(p), f),
                    |p| mix3(m0.sample_linear_ch3::<1, 2>(p), m1.sample_linear_ch3::<1, 2>(p), f),
                ),
            }
        }
        TexRef::Mip(m) => aberrate_loops::<LINEAR>(
            to_lin,
            uv,
            off,
            o,
            |p| m.sample_linear_ch3::<0, 1>(p),
            |p| m.sample_linear_ch3::<1, 2>(p),
        ),
        TexRef::Frame(f) => aberrate_loops::<LINEAR>(
            to_lin,
            uv,
            off,
            o,
            |p| f.sample_linear_ch3::<0, 1>(p),
            |p| f.sample_linear_ch3::<1, 2>(p),
        ),
    }
}

#[inline(always)]
fn sample_glass_fast(is_linear: bool, to_lin: &FastPow, tex: TexRef<'_>, uv: [f32; 2], l: f32) -> [f32; 4] {
    lin4p_with(is_linear, to_lin, tex.sample_level(uv, l))
}

#[inline]
fn rows(u: &[f32], base: usize, x: [f32; 3]) -> [f32; 3] {
    [
        dot3(x, [u[base], u[base + 1], u[base + 2]]),
        dot3(x, [u[base + 4], u[base + 5], u[base + 6]]),
        dot3(x, [u[base + 8], u[base + 9], u[base + 10]]),
    ]
}

#[inline]
fn bias(u: &[f32], base: usize) -> [f32; 3] {
    [u[base + 3], u[base + 7], u[base + 11]]
}

#[inline]
fn face_matrix(u: &[f32], x0: [f32; 3]) -> [f32; 3] {
    let mut x = x0;
    let mlc = u[ul::FACE_COLOR_MATRIX_MAX_LUMA_COMPLEMENT];
    if mlc > 0. {
        let luma = dot3([0.2126, 0.7152, 0.0722], x);
        let k = saturate(1. - luma * mlc);
        let t = (1. - k) * 0.3 + 1.;
        x = mix3([k * luma; 3], [k * x[0], k * x[1], k * x[2]], t);
    }
    let r = rows(u, ul::FACE_CM0, x);
    let b = bias(u, ul::FACE_CM0);
    [r[0] + b[0], r[1] + b[1], r[2] + b[2]]
}

#[inline]
fn blur_radius(u: &[f32], x: f32) -> f32 {
    let d = u4(u, ul::BLUR_DIST0);
    let s0 = u[ul::BLUR_ALPHA0 + 1] * ramp(x, d[0], d[1]);
    let s1 = u[ul::BLUR_ALPHA0 + 2] * ramp(x, d[1], d[2]);
    let s2 = u[ul::BLUR_ALPHA0 + 3] * ramp(x, d[2], d[3]);
    u[ul::BLUR_RADIUS] * (u[ul::BLUR_ALPHA0] - ((s0 + s1) + s2))
}

#[inline]
fn disp_scale(u: &[f32]) -> [f32; 2] {
    let x = u4(u, ul::SHAPE_XFORM);
    if x[2] > 0. { [x[2], x[3]] } else { [1., 1.] }
}

struct GlassCtx<'a> {
    u: &'a [f32],
    sdf_ctx: SdfCtx,
    is_linear: bool,
    to_lin: &'static FastPow,
    to_enc: &'static FastPow,
    has_c: bool,
    has_r: bool,
    has_e: bool,
    stroke: bool,
    size: [f32; 2],
    capture_origin: [f32; 2],
    pts_to_texels: f32,
    shadow_offset: [f32; 2],
    shadow_inv_radius: f32,
    shadow_opacity: f32,
    shadow_contrib: f32,
    shadow_face_opacity: f32,
    shadow_amount: f32,
    shadow_inv_height: f32,
    shadow_dist_offset: f32,
    shadow_blur_lod: f32,
    shadow_bias: [f32; 3],
    ring_op: f32,
    ring_mask: f32,
    ring_offset: [f32; 2],
    ring_inv_r: f32,
    ring_stroke_scaled: f32,
    dm: [f32; 4],
    shape_scale: Option<[f32; 2]>,
    kh: f32,
    kh_offset: f32,
    kh_spread: f32,
    kh_inv_spread: f32,
    kh_dir: [f32; 2],
    kh_amount: f32,
    kh_bias: f32,
    kh_ext: f32,
    kh_bias_corr: bool,
    aberr: f32,
    aberr_inv_h: f32,
    aberr_offset: f32,
    aberr_r1: [f32; 2],
    aberr_r2: [f32; 2],
    aberr_ds: [f32; 2],
    aberr_texel4: [f32; 2],
    blur_fill_enabled: bool,
    blur_fill_lod: f32,
    blur_fill_ox: f32,
    blur_fill_oy: f32,
    blur_fill_dk: f32,
    blur_fill_lt: f32,
    blur_fill_no: f32,
    refr_op: f32,
    face_op: f32,
    bleed_op: f32,
    bleed_lod: f32,
    bleed_bias: [f32; 3],
    bleed_darken: [f32; 2],
    hold_op: f32,
    clamp_limit: f32,
    preserve_hue: bool,
    edr: f32,
    interior_r: f32,
    interior_lod: f32,
}

impl<'a> GlassCtx<'a> {
    fn new(u: &'a [f32], tex: TexRef<'_>, sdf: TexRef<'_>, q: [f32; 4]) -> Self {
        let dims = tex.dims();
        let size = [dims[0] as f32, dims[1] as f32];
        let (to_lin, to_enc) = srgb_powers();
        let has_c = u[ul::FLAG_C] > 0.5;
        let dm = u4(u, ul::DISPLACEMENT_MAT);
        let sx = u[ul::SHAPE_XFORM + 2];
        let shape_scale = (sx > 0.).then_some([sx, u[ul::SHAPE_XFORM + 3]]);
        let a = u2(u, ul::ABERRATION_DIR);
        let aberr_r1 = [dot2([dm[0], dm[1]], a), a[0] * dm[1] - a[1] * dm[0]];
        let aberr_r2 = [dot2([dm[2], dm[3]], a), a[0] * dm[3] - a[1] * dm[2]];
        let blur_fill_lod = lod(u[ul::BLUR_FILL_BLUR_RADIUS]);
        let ring_inv_r = 1. / u[ul::RING_SHADOW_RADIUS].max(EPS);
        let kh_spread = u[ul::KEY_FILL_HIGHLIGHT_SPREAD];
        Self {
            u,
            sdf_ctx: SdfCtx::new(u, sdf, q),
            is_linear: linear_light(u),
            to_lin,
            to_enc,
            has_c,
            has_r: u[ul::FLAG_R] > 0.5,
            has_e: u[ul::FLAG_E] > 0.5,
            stroke: u[ul::STROKE_MODE] > 0.5,
            size,
            capture_origin: [u[ul::CAPTURE_ORIGIN], u[ul::CAPTURE_ORIGIN + 1]],
            pts_to_texels: u[ul::POINTS_TO_TEXELS],
            shadow_offset: [u[ul::SHADOW_OFFSET], u[ul::SHADOW_OFFSET + 1]],
            shadow_inv_radius: u[ul::SHADOW_INV_RADIUS],
            shadow_opacity: u[ul::SHADOW_OPACITY],
            shadow_contrib: u[ul::SHADOW_CONTRIBUTION],
            shadow_face_opacity: u[ul::SHADOW_FACE_OPACITY],
            shadow_amount: u[ul::SHADOW_AMOUNT],
            shadow_inv_height: u[ul::SHADOW_INV_HEIGHT],
            shadow_dist_offset: u[ul::SHADOW_DIST_OFFSET],
            shadow_blur_lod: lod(u[ul::SHADOW_BLUR_RADIUS]),
            shadow_bias: bias(u, ul::SHADOW_CM0),
            ring_op: if has_c { u[ul::RING_SHADOW_OPACITY] } else { 0. },
            ring_mask: u[ul::RING_SHADOW_MASK],
            ring_offset: [u[ul::RING_SHADOW_OFFSET], u[ul::RING_SHADOW_OFFSET + 1]],
            ring_inv_r,
            ring_stroke_scaled: u[ul::RING_SHADOW_STROKE_WIDTH] * ring_inv_r,
            dm,
            shape_scale,
            kh: u[ul::KEY_FILL_HIGHLIGHT_HEIGHT],
            kh_offset: u[ul::KEY_FILL_HIGHLIGHT_EFFECT_OFFSET],
            kh_spread,
            kh_inv_spread: 1. / (1. - kh_spread).max(EPS),
            kh_dir: u2(u, ul::KEY_FILL_HIGHLIGHT_DIR),
            kh_amount: u[ul::KEY_FILL_HIGHLIGHT_AMOUNT],
            kh_bias: u[ul::KEY_FILL_HIGHLIGHT_COLOR_BIAS],
            kh_ext: u[ul::HIGHLIGHT_EXTENSION],
            kh_bias_corr: u[ul::WANTS_HIGHLIGHT_BIAS_CORRECTION] > 0.5,
            aberr: u[ul::ABERRATION_AMOUNT],
            aberr_inv_h: u[ul::INV_ABERRATION_HEIGHT],
            aberr_offset: u[ul::ABERRATION_OFFSET],
            aberr_r1,
            aberr_r2,
            aberr_ds: disp_scale(u),
            aberr_texel4: [0.25 / size[0], 0.25 / size[1]],
            blur_fill_enabled: has_c && u[ul::BLUR_FILL_ENABLED] > 0.5,
            blur_fill_lod,
            blur_fill_ox: (blur_fill_lod * 0.25) / size[0],
            blur_fill_oy: -((blur_fill_lod * 0.25) / size[1]),
            blur_fill_dk: u[ul::BLUR_FILL_DARKEN_OPACITY],
            blur_fill_lt: u[ul::BLUR_FILL_LIGHTEN_OPACITY],
            blur_fill_no: u[ul::BLUR_FILL_NORMAL_OPACITY],
            refr_op: u[ul::REFRACTION_OPACITY],
            face_op: u[ul::FACE_OPACITY],
            bleed_op: u[ul::EDGE_BLEED_OPACITY],
            bleed_lod: lod(u[ul::EDGE_BLEED_BLUR_RADIUS]),
            bleed_bias: bias(u, ul::BLEED_CM0),
            bleed_darken: u2(u, ul::BLEED_DARKEN),
            hold_op: u[ul::HOLDING_TONE_OPACITY],
            clamp_limit: u[ul::CLAMP_LIMIT],
            preserve_hue: u[ul::PRESERVE_HUE] > 0.5,
            edr: u[ul::EDR_SCALE],
            interior_r: u[ul::BLUR_ALPHA0] * u[ul::BLUR_RADIUS],
            interior_lod: lod(u[ul::BLUR_ALPHA0] * u[ul::BLUR_RADIUS]),
        }
    }
}

#[inline(always)]
fn lod_cached(ctx: &GlassCtx<'_>, r: f32) -> f32 {
    if r == ctx.interior_r {
        ctx.interior_lod
    } else {
        lod(r)
    }
}

fn glass_pixel_ctx(
    ctx: &GlassCtx<'_>,
    tex: TexRef<'_>,
    sdf: TexRef<'_>,
    pt: [f32; 2],
    s: [f32; 4],
    fw: f32,
) -> [f32; 4] {
    if ctx.is_linear {
        glass_pixel_inner::<true>(ctx, tex, sdf, pt, s, fw)
    } else {
        glass_pixel_inner::<false>(ctx, tex, sdf, pt, s, fw)
    }
}

fn glass_pixel_inner<const LINEAR: bool>(
    ctx: &GlassCtx<'_>,
    tex: TexRef<'_>,
    sdf: TexRef<'_>,
    pt: [f32; 2],
    s: [f32; 4],
    fw: f32,
) -> [f32; 4] {
    if ctx.sdf_ctx.is_tex && !ctx.sdf_ctx.covered(pt) {
        return [0.; 4];
    }
    let u = ctx.u;
    let d = s[0];
    let n = [s[1], s[2]];
    let alpha = s[3] * saturate(-d / fw + 0.5);
    let outside = alpha < 1.;
    let sh2 = if outside {
        ctx.sdf_ctx.eval(
            sdf,
            [pt[0] + ctx.shadow_offset[0], pt[1] + ctx.shadow_offset[1]],
            true,
        )
    } else {
        [0.; 4]
    };

    let mut hl = 0.0f32;
    if ctx.has_c && ctx.kh > 0. {
        let eo = ctx.kh_offset + d;
        let neo = -eo;
        let hw = fw * 0.5;
        let skip = (eo >= hw) || if ctx.stroke { alpha >= 1. } else { ctx.kh + hw <= neo };
        if !skip {
            let ifw = 1. / fw;
            let (f, gate) = if ctx.stroke {
                (1., 1. - alpha)
            } else {
                let t = 1. - saturate(neo / ctx.kh);
                (
                    mix(if t != 0. { 1. } else { 0. }, t, 0.75),
                    saturate((eo + ctx.kh) * ifw + 0.5),
                )
            };
            let m = (f * gate) * saturate(neo * ifw + 0.5);
            let dd = dot2(ctx.kh_dir, n);
            let kx = saturate((dd - ctx.kh_spread) * ctx.kh_inv_spread) * m;
            let ky = saturate((-dd - ctx.kh_spread) * ctx.kh_inv_spread) * m;
            let kx = kx / (ctx.kh_amount * (1. - kx) + 1.).max(EPS);
            let ky = ky / (ctx.kh_amount * (1. - ky) + 1.).max(EPS);
            hl = kx + ky;
        }
    }

    let mut ring = 0.0f32;
    if ctx.ring_op > 0. && (alpha > 0. || ctx.ring_mask < 1.) {
        let rs = ctx.sdf_ctx.eval(
            sdf,
            [pt[0] + ctx.ring_offset[0], pt[1] + ctx.ring_offset[1]],
            true,
        );
        let a = ctx.ring_inv_r * rs[0];
        let b = a + ctx.ring_stroke_scaled;
        let g = saturate(gauss_cdf(a, 0.176_757_81) - gauss_cdf(b, 0.176_757_81));
        ring = ((ctx.ring_op * rs[3]) * g) * mix(1., alpha, ctx.ring_mask);
    }

    let sh = if outside {
        (gauss_cdf(ctx.shadow_inv_radius * sh2[0], 0.25) * sh2[3]) * ctx.shadow_opacity
    } else {
        0.
    };
    if outside && alpha == 0. && sh < EPS && hl < EPS && ring < EPS {
        return [0.; 4];
    }

    let uv = [
        (pt[0] - ctx.capture_origin[0]) * ctx.pts_to_texels / ctx.size[0],
        (pt[1] - ctx.capture_origin[1]) * ctx.pts_to_texels / ctx.size[1],
    ];
    let mut big_n = [dot2(n, [ctx.dm[0], ctx.dm[1]]), dot2(n, [ctx.dm[2], ctx.dm[3]])];
    if let Some(sc) = ctx.shape_scale {
        big_n[0] *= sc[0];
        big_n[1] *= sc[1];
    }

    let mut shadow = [0.0f32; 4];
    if outside {
        let k = ctx.shadow_contrib;
        let sb = ctx.shadow_bias;
        let mut sc = [sb[0], sb[1], sb[2], ctx.shadow_face_opacity];
        if ctx.has_e && k > EPS {
            let off = bevel(ctx.shadow_amount, ctx.shadow_inv_height, -(ctx.shadow_dist_offset + d));
            let x = unpremul(sample_glass_fast(
                LINEAR,
                ctx.to_lin,
                tex,
                [off * big_n[0] + uv[0], off * big_n[1] + uv[1]],
                ctx.shadow_blur_lod,
            ));
            let r = rows(u, ul::SHADOW_CM0, x);
            sc = [
                r[0] * k + sb[0],
                r[1] * k + sb[1],
                r[2] * k + sb[2],
                mix(ctx.shadow_face_opacity, 1., k),
            ];
        }
        shadow = scale4(sc, sh);
    }

    let mut body = [0.0f32; 4];
    if alpha > 0. {
        let negd = -d;
        let mut r = u[ul::BLUR_ALPHA0] * u[ul::BLUR_RADIUS];
        let mut uv_i = uv;
        if ctx.has_r {
            let off = bevel(u[ul::INNER_REFRACTION_AMOUNT], u[ul::INNER_REFRACTION_INV_HEIGHT], negd);
            r = blur_radius(u, off + d);
            if ctx.has_e {
                let qx = half_round(off * big_n[0] + uv[0]);
                let qy = half_round(off * -big_n[1] + (1. - uv[1]));
                uv_i = [qx, 1. - qy];
            } else {
                uv_i = [off * big_n[0] + uv[0], off * big_n[1] + uv[1]];
            }
        }
        let c0 = if ctx.has_r && ctx.has_e && ctx.aberr != 0. {
            let big_v = [dot2(ctx.aberr_r2, n) * ctx.aberr_ds[1], dot2(ctx.aberr_r1, n) * ctx.aberr_ds[0]];
            let off_a = bevel(ctx.aberr, ctx.aberr_inv_h, negd - ctx.aberr_offset);
            aberrate_fast::<LINEAR>(
                ctx.to_lin,
                tex,
                uv_i,
                [off_a * big_v[0], off_a * big_v[1]],
                lod_cached(ctx, r),
                ctx.aberr_texel4,
            )
        } else {
            let s0 = sample_glass_fast(LINEAR, ctx.to_lin, tex, uv_i, lod_cached(ctx, r));
            let f = flush3([s0[0], s0[1], s0[2]]);
            [f[0], f[1], f[2], s0[3]]
        };
        let denom = c0[3].max(EPS);
        let base = [c0[0] / denom, c0[1] / denom, c0[2] / denom];
        let mut c = [base[0], base[1], base[2], 1.];

        if ctx.blur_fill_enabled {
            let fb = unpremul(scale4(
                add4(
                    sample_glass_fast(
                        LINEAR,
                        ctx.to_lin,
                        tex,
                        [uv[0] - ctx.blur_fill_ox, uv[1] - ctx.blur_fill_oy],
                        ctx.blur_fill_lod,
                    ),
                    sample_glass_fast(
                        LINEAR,
                        ctx.to_lin,
                        tex,
                        [uv[0] + ctx.blur_fill_ox, uv[1] + ctx.blur_fill_oy],
                        ctx.blur_fill_lod,
                    ),
                ),
                0.5,
            ));
            let rem = 1. - (ctx.blur_fill_dk + ctx.blur_fill_lt);
            let t = [
                ctx.blur_fill_lt * base[0].max(fb[0]) + ctx.blur_fill_dk * base[0].min(fb[0]) + rem * base[0],
                ctx.blur_fill_lt * base[1].max(fb[1]) + ctx.blur_fill_dk * base[1].min(fb[1]) + rem * base[1],
                ctx.blur_fill_lt * base[2].max(fb[2]) + ctx.blur_fill_dk * base[2].min(fb[2]) + rem * base[2],
            ];
            let m = mix3(t, fb, ctx.blur_fill_no);
            c = [m[0], m[1], m[2], 1.];
        }
        if ctx.has_r && ctx.refr_op > 0. {
            let t = ramp(d, u[ul::REFRACTION_THRESHOLD0], u[ul::REFRACTION_THRESHOLD1]);
            if t > 0. {
                let off = bevel(u[ul::OUTER_REFRACTION_AMOUNT], u[ul::OUTER_REFRACTION_INV_HEIGHT], negd);
                let rr = sample_glass_fast(
                    LINEAR,
                    ctx.to_lin,
                    tex,
                    [off * big_n[0] + uv[0], off * big_n[1] + uv[1]],
                    lod_cached(ctx, blur_radius(u, off + d)),
                );
                let rf = flush3([rr[0], rr[1], rr[2]]);
                c = mix4(c, [rf[0], rf[1], rf[2], rr[3]], ctx.refr_op * t);
            }
        }
        if ctx.face_op > 0. {
            let fm = face_matrix(u, [c[0], c[1], c[2]]);
            let m = mix3([c[0], c[1], c[2]], fm, ctx.face_op);
            c = [m[0], m[1], m[2], c[3]];
        }
        if ctx.has_e && ctx.bleed_op != 0. {
            let t = ramp(d, u[ul::EDGE_BLEED_DIST0], u[ul::EDGE_BLEED_DIST1]);
            if t > 0. {
                let off = bevel(u[ul::EDGE_BLEED_AMOUNT], u[ul::EDGE_BLEED_INV_HEIGHT], negd);
                let bb = unpremul(sample_glass_fast(
                    LINEAR,
                    ctx.to_lin,
                    tex,
                    [off * big_n[0] + uv[0], off * big_n[1] + uv[1]],
                    ctx.bleed_lod,
                ));
                let br = rows(u, ul::BLEED_CM0, bb);
                let bc = [br[0] + ctx.bleed_bias[0], br[1] + ctx.bleed_bias[1], br[2] + ctx.bleed_bias[2]];
                let luma = saturate(dot3([c[0], c[1], c[2]], [0.2125, 0.7154, 0.0721]));
                let mut k = ctx.bleed_darken[0] * luma + ctx.bleed_darken[1];
                k = (k * k) * t;
                let m = mix3([c[0], c[1], c[2]], bc, (k * k) * ctx.bleed_op);
                c = [m[0], m[1], m[2], c[3]];
            }
        }
        body = c;
    }

    let mut col = mix4(shadow, body, alpha);
    col = [
        col[0] * (1. - ring),
        col[1] * (1. - ring),
        col[2] * (1. - ring),
        col[3] * (1. - ring) + ring,
    ];

    if hl > EPS {
        let a = col[3];
        let mut rgb = [col[0], col[1], col[2]];
        let mut src = [0.; 3];
        if a < 1. {
            src = unpremul(sample_glass_fast(LINEAR, ctx.to_lin, tex, uv, 0.));
            let mut sp = src;
            if ctx.face_op > 0. {
                let mut f = face_matrix(u, src);
                if ctx.kh_bias_corr {
                    let neg = ctx.kh_bias < 0.;
                    for c in 0..3 {
                        f[c] = if neg { f[c].min(src[c]) } else { f[c].max(src[c]) };
                    }
                }
                sp = mix3(src, f, ctx.face_op * hl);
            }
            for c in 0..3 {
                rgb[c] += sp[c] * (1. - a);
            }
        }
        let b = ctx.kh_bias * hl;
        let cc = [
            (b * (-2. * rgb[0] + 3.) + 1.) * rgb[0],
            (b * (-2. * rgb[1] + 3.) + 1.) * rgb[1],
            (b * (-2. * rgb[2] + 3.) + 1.) * rgb[2],
        ];
        let na = (1. - a) * (ctx.kh_ext * hl) + a;
        col = [
            cc[0] - (1. - na) * src[0],
            cc[1] - (1. - na) * src[1],
            cc[2] - (1. - na) * src[2],
            na,
        ];
    }

    if ctx.hold_op > 0. {
        let t = 1. - saturate((d - u[ul::SDR_SHADOW_DIST0]) * u[ul::SDR_SHADOW_INV]);
        let sa = saturate(col[3]);
        let denom = col[3].max(EPS);
        let sw = u[ul::SDR_WHITE_VALUE];
        col = mix4(
            col,
            [
                sw * col[0] * sa / denom,
                sw * col[1] * sa / denom,
                sw * col[2] * sa / denom,
                sa,
            ],
            t * ctx.hold_op,
        );
    }

    if ctx.clamp_limit > 0. {
        let denom = col[3].max(EPS);
        let mut x = [col[0] / denom, col[1] / denom, col[2] / denom];
        if ctx.preserve_hue {
            let m = x[0].max(x[1]).max(x[2]);
            if m > ctx.clamp_limit {
                let s = ctx.clamp_limit / m;
                x = [x[0] * s, x[1] * s, x[2] * s];
            }
        } else {
            x = [
                x[0].clamp(-0.75, ctx.clamp_limit),
                x[1].clamp(-0.75, ctx.clamp_limit),
                x[2].clamp(-0.75, ctx.clamp_limit),
            ];
        }
        col = [x[0] * col[3], x[1] * col[3], x[2] * col[3], col[3]];
    }

    enc4p_with(
        LINEAR,
        ctx.to_enc,
        [ctx.edr * col[0], ctx.edr * col[1], ctx.edr * col[2], col[3]],
    )
}

#[inline]
fn matrix_row(v: &[f32], i: usize, x: [f32; 3], a: f32) -> f32 {
    x[0] * v[i] + x[1] * v[i + 1] + x[2] * v[i + 2] + a * v[i + 3] + v[i + 4]
}

#[inline]
fn vibrant(v: &[f32], src_a: f32, dst: [f32; 4], clampv: f32, eight_bit: bool) -> [f32; 4] {
    let denom = dst[3].max(1e-6);
    let x = [dst[0] / denom, dst[1] / denom, dst[2] / denom];
    let da = dst[3];
    let mut u = [
        matrix_row(v, 0, x, da),
        matrix_row(v, 5, x, da),
        matrix_row(v, 10, x, da),
    ];
    let a = saturate(matrix_row(v, 15, x, da));
    if clampv > 0. {
        u = [
            u[0].clamp(-0.75, clampv),
            u[1].clamp(-0.75, clampv),
            u[2].clamp(-0.75, clampv),
        ];
    }
    let mut c = [u[0] * a * src_a, u[1] * a * src_a, u[2] * a * src_a, a * src_a];
    if eight_bit {
        c = quantize4(c);
    }
    over4(dst, c)
}

fn bezier_y(x: f32, b: [f32; 4]) -> f32 {
    let mut lo = 0.0f32;
    let mut hi = 1.0f32;
    let mut t = x;
    for _ in 0..24 {
        t = 0.5 * (lo + hi);
        let u = 1. - t;
        if 3. * u * u * t * b[0] + 3. * u * t * t * b[2] + t * t * t < x {
            lo = t;
        } else {
            hi = t;
        }
    }
    let u = 1. - t;
    3. * u * u * t * b[1] + 3. * u * t * t * b[3] + t * t * t
}

#[inline]
fn band(big_d: f32, fw: f32, height: f32, curvature: f32, spread: f32, dir: f32) -> f32 {
    let t = saturate(big_d / height);
    saturate(big_d / fw + 0.5)
        * mix(if t < 1. { 1. } else { 0. }, 1. - t, curvature)
        * saturate((height - big_d) / fw + 0.5)
        * saturate((dir - spread) / (1. - spread).max(1e-6))
}

#[inline]
fn gain(i: f32, k: f32) -> f32 {
    i / (-k * i + k + 1.).max(1e-6)
}

#[inline]
fn squircle_coverage(pt: [f32; 2], r: [f32; 4], radius: f32, scale: f32) -> f32 {
    let h = [r[2] * 0.5, r[3] * 0.5];
    let rr = radius.max(0.01).min(h[0].min(h[1]));
    let s = [
        saturate((-1.528665 + h[0] / rr) * -1.8915572),
        saturate((-1.528665 + h[1] / rr) * -1.8915572),
    ];
    let q = [(pt[0] - (r[0] + h[0])).abs(), (pt[1] - (r[1] + h[1])).abs()];
    saturate(0.5 - supercircle_sdf(q, h, rr, s)[0] * scale)
}

#[inline]
fn stretched_coverage(p: &[f32], pt: [f32; 2], r: [f32; 4], radius: f32) -> f32 {
    if p[37] <= 0. {
        return squircle_coverage(pt, r, radius, p[22]);
    }
    let stretch = [p[37], p[38]];
    let centre = [r[0] + r[2] * 0.5, r[1] + r[3] * 0.5];
    let size = [r[2] / stretch[0], r[3] / stretch[1]];
    let mapped = [
        centre[0] + (pt[0] - centre[0]) / stretch[0],
        centre[1] + (pt[1] - centre[1]) / stretch[1],
    ];
    squircle_coverage(
        mapped,
        [centre[0] - size[0] * 0.5, centre[1] - size[1] * 0.5, size[0], size[1]],
        radius,
        p[22],
    )
}

#[inline]
fn erf_approx(x: f32) -> f32 {
    let s = if x < 0. { -1. } else { 1. };
    let a = x.abs();
    let t = 1. / (1. + 0.3275911 * a);
    let y = 1.
        - (((((1.061405429 * t - 1.453152027) * t + 1.421413741) * t - 0.284496736) * t
            + 0.254829592)
            * t)
            * (-a * a).exp();
    s * y
}

#[inline]
fn control_box_shadow(at: [f32; 2], centre: [f32; 2], half_side: f32, sigma: f32) -> f32 {
    let k = 1. / (sigma * std::f32::consts::SQRT_2);
    let u = [at[0] - centre[0], at[1] - centre[1]];
    let fx = 0.5 * (erf_approx((u[0] + half_side) * k) - erf_approx((u[0] - half_side) * k));
    let fy = 0.5 * (erf_approx((u[1] + half_side) * k) - erf_approx((u[1] - half_side) * k));
    fx * fy
}

fn sampled_shadow(p: &[f32], aux: TexRef<'_>, pt: [f32; 2], centre: [f32; 2], half_side: f32, pitch: f32) -> f32 {
    let rt = half_side / pitch;
    let sigma = 0.9153 * rt + 0.1518;
    let k = 1. / (sigma * std::f32::consts::SQRT_2);
    let reach = 3.05 * sigma;
    let uv = [
        (pt[0] - (centre[0] - half_side)) / pitch - 0.5,
        (pt[1] - (centre[1] - half_side)) / pitch - 0.5,
    ];
    let i0 = [uv[0].floor(), uv[1].floor()];
    let fr = [uv[0] - i0[0], uv[1] - i0[1]];
    let tt = [i0[0] + 0.5, i0[0] + 1.5, i0[1] + 0.5, i0[1] + 1.5];
    let mut f = [0.0f32; 4];
    for q in 0..4 {
        let t = tt[q];
        if !(t + reach < 0. || t - 2. * rt > reach) {
            f[q] = 0.5 * (erf_approx(t.min(reach) * k) - erf_approx((t - 2. * rt).max(-reach) * k));
        }
    }
    let big_a = 0.7783 * 255.;
    let (mut t00, mut t10, mut t01, mut t11) = (
        (big_a * f[0] * f[2]).round(),
        (big_a * f[1] * f[2]).round(),
        (big_a * f[0] * f[3]).round(),
        (big_a * f[1] * f[3]).round(),
    );
    if p[73] > 0.5 {
        let texel = |i: i32, j: i32| {
            let at_x = i.wrapping_add(p[82] as i32);
            let at_y = (p[83] as i32).wrapping_sub(j);
            let dims = aux.dims();
            if at_x < 0 || at_y < 0 || at_x >= dims[0] as i32 || at_y >= dims[1] as i32 {
                0.
            } else {
                (aux.load(at_x, at_y)[0] * 255.).round()
            }
        };
        let (ix, iy) = (i0[0] as i32, i0[1] as i32);
        t00 = texel(ix, iy);
        t10 = texel(ix.wrapping_add(1), iy);
        t01 = texel(ix, iy.wrapping_add(1));
        t11 = texel(ix.wrapping_add(1), iy.wrapping_add(1));
    }
    mix(mix(t00, t10, fr[0]), mix(t01, t11, fr[0]), fr[1]) / 255.
}

#[inline]
fn vibrant_source(p: &[f32], coverage: f32, dst: [f32; 4], clampv: f32) -> [f32; 4] {
    let denom = dst[3].max(EPS);
    let x = [dst[0] / denom, dst[1] / denom, dst[2] / denom];
    let da = dst[3];
    let v = [
        x[0] * p[0] + x[1] * p[1] + x[2] * p[2] + p[3] * da + p[4],
        x[0] * p[5] + x[1] * p[6] + x[2] * p[7] + p[8] * da + p[9],
        x[0] * p[10] + x[1] * p[11] + x[2] * p[12] + p[13] * da + p[14],
        x[0] * p[15] + x[1] * p[16] + x[2] * p[17] + p[18] * da + p[19],
    ];
    let a = saturate(v[3]);
    let mut c = [
        v[0] * a * coverage,
        v[1] * a * coverage,
        v[2] * a * coverage,
        a * coverage,
    ];
    if clampv > 0. {
        let cd = c[3].max(EPS);
        let u = [
            (c[0] / cd).clamp(-0.75, clampv),
            (c[1] / cd).clamp(-0.75, clampv),
            (c[2] / cd).clamp(-0.75, clampv),
        ];
        c = [u[0] * c[3], u[1] * c[3], u[2] * c[3], c[3]];
    }
    c
}

#[inline]
fn over4(dst: [f32; 4], c: [f32; 4]) -> [f32; 4] {
    let inv = 1. - c[3];
    [
        dst[0] * inv + c[0],
        dst[1] * inv + c[1],
        dst[2] * inv + c[2],
        dst[3] * inv + c[3],
    ]
}

#[inline]
fn quantize4(c: [f32; 4]) -> [f32; 4] {
    c.map(|v| (saturate(v) * 255.).round() / 255.)
}

#[inline]
fn quad_fwidth(d: [f32; 4], floor: f32) -> [f32; 4] {
    [
        ((d[1] - d[0]).abs() + (d[2] - d[0]).abs()).max(floor),
        ((d[1] - d[0]).abs() + (d[3] - d[1]).abs()).max(floor),
        ((d[3] - d[2]).abs() + (d[2] - d[0]).abs()).max(floor),
        ((d[3] - d[2]).abs() + (d[3] - d[1]).abs()).max(floor),
    ]
}

#[inline]
fn flood_alpha(mask: TexRef<'_>, x: i32, y: i32) -> f32 {
    let dims = mask.dims();
    if x < 0 || y < 0 || x >= dims[0] as i32 || y >= dims[1] as i32 {
        0.
    } else {
        half_round(mask.load(x, y)[0])
    }
}

#[inline]
fn flood_seed(seeds: TexRef<'_>, x: i32, y: i32) -> [u32; 2] {
    let dims = seeds.dims();
    if x < 0 || y < 0 || x >= dims[0] as i32 || y >= dims[1] as i32 {
        [0, 0]
    } else {
        let v = seeds.load(x, y).map(|c| (c * 255.).round() as u32);
        [v[0] + (v[1] << 8), v[2] + (v[3] << 8)]
    }
}

#[inline]
fn flood_pack(s: [u32; 2]) -> [f32; 4] {
    [
        (s[0] & 255) as f32 / 255.,
        (s[0] >> 8) as f32 / 255.,
        (s[1] & 255) as f32 / 255.,
        (s[1] >> 8) as f32 / 255.,
    ]
}

fn diamond(c: [f32; 4], ax1: [f32; 4], dg: [f32; 4], ax2: [f32; 4]) -> [f32; 4] {
    let mut r = [0.0f32; 4];
    for i in 0..4 {
        r[i] = ax2[i] * 0.05633544921875
            + ax1[i] * 0.0902099609375
            + dg[i] * 0.07708740234375
            + c[i] * 0.10546875;
    }
    for ch in &mut r[..3] {
        if ch.abs() < 0.0001 {
            *ch = 0.;
        }
    }
    r
}

fn resolve_tex<'a>(
    binding: &Binding,
    frame: Option<&'a FrameBuf>,
    textures: &'a [TextureBuf],
    images: &'a [TextureBuf],
) -> Option<TexRef<'a>> {
    match *binding {
        Binding::Frame => Some(TexRef::Frame(frame?)),
        Binding::Texture(i) => Some(TexRef::Texture(textures.get(i)?)),
        Binding::TextureMip(i, mip) => Some(TexRef::Mip(textures.get(i)?.mips.get(mip as usize)?)),
        Binding::Image(i) => Some(TexRef::Texture(images.get(i)?)),
        _ => None,
    }
}

fn resolve_uniform(binding: &Binding) -> Option<&[f32]> {
    match binding {
        Binding::Uniform(v) => Some(v),
        _ => None,
    }
}

fn resolve_storage(binding: &Binding) -> Option<&[f32]> {
    match binding {
        Binding::Storage(v) => Some(v),
        _ => None,
    }
}

fn write_mip_rows(
    dst: &mut Mip,
    lim_x: usize,
    lim_y: usize,
    effort: usize,
    pixel: impl Fn(usize, usize) -> [f32; 4] + Sync,
) {
    let width = dst.width;
    let lim_x = lim_x.min(width);
    let lim_y = lim_y.min(dst.height);
    if lim_x == 0 || lim_y == 0 {
        return;
    }
    let n_workers = lens_workers(lim_x * lim_y * effort, lim_y);
    let per = strip_rows(lim_y, n_workers, 4);
    match &mut dst.data {
        MipData::Rgba8(b) => {
            par_strips(
                b[..lim_y * width * 4].chunks_mut(per * width * 4).enumerate(),
                n_workers,
                |(ci, chunk)| {
                    let y0 = ci * per;
                    for (ly, row) in chunk.chunks_exact_mut(width * 4).enumerate() {
                        let y = y0 + ly;
                        for (x, out) in row[..lim_x * 4].as_chunks_mut::<4>().0.iter_mut().enumerate() {
                            let v = pixel(x, y);
                            *out = [to_u8(v[0]), to_u8(v[1]), to_u8(v[2]), to_u8(v[3])];
                        }
                    }
                },
            );
        }
        MipData::Rgba16F(f) => {
            par_strips(
                f[..lim_y * width * 4].chunks_mut(per * width * 4).enumerate(),
                n_workers,
                |(ci, chunk)| {
                    let y0 = ci * per;
                    for (ly, row) in chunk.chunks_exact_mut(width * 4).enumerate() {
                        let y = y0 + ly;
                        for (x, out) in row[..lim_x * 4].as_chunks_mut::<4>().0.iter_mut().enumerate() {
                            let v = pixel(x, y);
                            *out = [
                                half_round(v[0]),
                                half_round(v[1]),
                                half_round(v[2]),
                                half_round(v[3]),
                            ];
                        }
                    }
                },
            );
        }
        MipData::R32F(f) => {
            par_strips(
                f[..lim_y * width].chunks_mut(per * width).enumerate(),
                n_workers,
                |(ci, chunk)| {
                    let y0 = ci * per;
                    for (ly, row) in chunk.chunks_exact_mut(width).enumerate() {
                        let y = y0 + ly;
                        for (x, out) in row[..lim_x].iter_mut().enumerate() {
                            *out = pixel(x, y)[0];
                        }
                    }
                },
            );
        }
        MipData::R8(b) => {
            par_strips(
                b[..lim_y * width].chunks_mut(per * width).enumerate(),
                n_workers,
                |(ci, chunk)| {
                    let y0 = ci * per;
                    for (ly, row) in chunk.chunks_exact_mut(width).enumerate() {
                        let y = y0 + ly;
                        for (x, out) in row[..lim_x].iter_mut().enumerate() {
                            *out = to_u8(pixel(x, y)[0]);
                        }
                    }
                },
            );
        }
    }
}

#[derive(Clone, Copy)]
struct PathSeg {
    sx: f32,
    sy: f32,
    sw: f32,
    ex: f32,
    ey: f32,
    denom: f32,
    min_x: f32,
    max_x: f32,
    min_y: f32,
    max_y: f32,
}

impl PathSeg {
    #[inline(always)]
    fn dist2(&self, px: f32, py: f32) -> f32 {
        let wx = px - self.sx;
        let wy = py - self.sy;
        let t = saturate((wx * self.ex + wy * self.ey) / self.denom);
        let qx = wx - t * self.ex;
        let qy = wy - t * self.ey;
        qx * qx + qy * qy
    }
}

#[derive(Clone, Copy)]
struct BvhNode {
    min_x: f32,
    max_x: f32,
    min_y: f32,
    max_y: f32,
    start: u32,
    count: u32,
    left: u32,
    right: u32,
}

impl BvhNode {
    #[inline(always)]
    fn lower_bound_d2(&self, px: f32, py: f32) -> f32 {
        let dx = (self.min_x - px).max(px - self.max_x).max(0.);
        let dy = (self.min_y - py).max(py - self.max_y).max(0.);
        dx * dx + dy * dy
    }
}

fn build_bvh(nodes: &mut Vec<BvhNode>, segs: &mut [PathSeg], start: usize, len: usize) -> u32 {
    let mut min_x = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for s in &segs[start..start + len] {
        min_x = min_x.min(s.min_x);
        max_x = max_x.max(s.max_x);
        min_y = min_y.min(s.min_y);
        max_y = max_y.max(s.max_y);
    }
    let pad_x = (min_x.abs().max(max_x.abs()) * 1e-5).max(1e-4);
    let pad_y = (min_y.abs().max(max_y.abs()) * 1e-5).max(1e-4);
    let idx = nodes.len() as u32;
    if len <= 8 {
        nodes.push(BvhNode {
            min_x: min_x - pad_x,
            max_x: max_x + pad_x,
            min_y: min_y - pad_y,
            max_y: max_y + pad_y,
            start: start as u32,
            count: len as u32,
            left: 0,
            right: 0,
        });
        return idx;
    }
    let slice = &mut segs[start..start + len];
    let mid = len / 2;
    if (max_x - min_x) >= (max_y - min_y) {
        slice.select_nth_unstable_by(mid, |a, b| {
            (a.min_x + a.max_x).total_cmp(&(b.min_x + b.max_x))
        });
    } else {
        slice.select_nth_unstable_by(mid, |a, b| {
            (a.min_y + a.max_y).total_cmp(&(b.min_y + b.max_y))
        });
    }
    nodes.push(BvhNode {
        min_x: min_x - pad_x,
        max_x: max_x + pad_x,
        min_y: min_y - pad_y,
        max_y: max_y + pad_y,
        start: start as u32,
        count: 0,
        left: 0,
        right: 0,
    });
    let left = build_bvh(nodes, segs, start, mid);
    let right = build_bvh(nodes, segs, start + mid, len - mid);
    nodes[idx as usize].left = left;
    nodes[idx as usize].right = right;
    idx
}

#[inline(always)]
fn query_bvh(
    nodes: &[BvhNode],
    segs: &[PathSeg],
    px: f32,
    py: f32,
    last_seg: &mut usize,
) -> f32 {
    let mut best = 1e30_f32;
    if *last_seg < segs.len() {
        let d2 = segs[*last_seg].dist2(px, py);
        if d2 < best {
            best = d2;
        }
    }
    let mut stack = [0u32; 32];
    let mut sp = 0usize;
    if !nodes.is_empty() && nodes[0].lower_bound_d2(px, py) <= best {
        stack[0] = 0;
        sp = 1;
    }
    while sp > 0 {
        sp -= 1;
        let node = &nodes[stack[sp] as usize];
        if node.lower_bound_d2(px, py) > best {
            continue;
        }
        if node.count > 0 {
            let s0 = node.start as usize;
            let s1 = s0 + node.count as usize;
            for (offset, seg) in segs[s0..s1].iter().enumerate() {
                let d2 = seg.dist2(px, py);
                if d2 < best {
                    best = d2;
                    *last_seg = s0 + offset;
                }
            }
        } else {
            let dl = nodes[node.left as usize].lower_bound_d2(px, py);
            let dr = nodes[node.right as usize].lower_bound_d2(px, py);
            if dl <= dr {
                if dr <= best && sp < 32 {
                    stack[sp] = node.right;
                    sp += 1;
                }
                if dl <= best && sp < 32 {
                    stack[sp] = node.left;
                    sp += 1;
                }
            } else {
                if dl <= best && sp < 32 {
                    stack[sp] = node.left;
                    sp += 1;
                }
                if dr <= best && sp < 32 {
                    stack[sp] = node.right;
                    sp += 1;
                }
            }
        }
    }
    best
}

#[inline(always)]
fn eval_entry13_row(
    m: &Mip,
    p: &[f32],
    flip: bool,
    lim_x: usize,
    y: usize,
    mut put: impl FnMut(usize, [f32; 4]),
) {
    let mh = m.height;
    let hm = mh as i32 - 1;
    let row_y = |by: f32, oy: f32| -> (usize, usize, f32) {
        let mut uy = by + oy * p[3];
        if flip {
            uy = 1. - uy;
        }
        let v = uy.clamp(0., 1.) * mh as f32 - 0.5;
        let iy = v.floor() as i32;
        let fy = v - iy as f32;
        (iy.clamp(0, hm) as usize, (iy + 1).clamp(0, hm) as usize, fy)
    };
    let gy = if flip { p[1] - 1. - y as f32 } else { y as f32 };
    let by = p[3] * (gy + 0.5);
    let ym2 = row_y(by, -2.);
    let ym1 = row_y(by, -1.);
    let y0 = row_y(by, 0.);
    let yp1 = row_y(by, 1.);
    let yp2 = row_y(by, 2.);
    for x in 0..lim_x {
        let bx = p[2] * (x as f32 + 0.5);
        let uxm2 = bx - 2. * p[2];
        let uxm1 = bx - p[2];
        let ux0 = bx;
        let uxp1 = bx + p[2];
        let uxp2 = bx + 2. * p[2];
        let dg = add4(
            add4(
                add4(
                    m.sample_linear_row(uxp1, ym1.0, ym1.1, ym1.2),
                    m.sample_linear_row(uxm1, ym1.0, ym1.1, ym1.2),
                ),
                m.sample_linear_row(uxm1, yp1.0, yp1.1, yp1.2),
            ),
            m.sample_linear_row(uxp1, yp1.0, yp1.1, yp1.2),
        );
        let ax1 = add4(
            add4(
                add4(
                    m.sample_linear_row(uxm1, y0.0, y0.1, y0.2),
                    m.sample_linear_row(ux0, ym1.0, ym1.1, ym1.2),
                ),
                m.sample_linear_row(uxp1, y0.0, y0.1, y0.2),
            ),
            m.sample_linear_row(ux0, yp1.0, yp1.1, yp1.2),
        );
        let ax2 = add4(
            add4(
                add4(
                    m.sample_linear_row(uxm2, y0.0, y0.1, y0.2),
                    m.sample_linear_row(ux0, ym2.0, ym2.1, ym2.2),
                ),
                m.sample_linear_row(uxp2, y0.0, y0.1, y0.2),
            ),
            m.sample_linear_row(ux0, yp2.0, yp2.1, yp2.2),
        );
        put(
            x,
            diamond(m.sample_linear_row(ux0, y0.0, y0.1, y0.2), ax1, dg, ax2),
        );
    }
}

fn take_compute_target(
    target: Target,
    textures: &mut [TextureBuf],
    image_out: &mut Option<&mut TextureBuf>,
    pool: &mut Vec<Mip>,
    need_zero: bool,
) -> Option<Mip> {
    let slot = match target {
        Target::Texture(i, mip) => textures.get_mut(i)?.mips.get_mut(mip as usize)?,
        Target::Image => image_out.as_mut()?.mips.first_mut()?,
        Target::Frame => return None,
    };
    let placeholder = Mip::empty(slot.width, slot.height, slot.format());
    let mut taken = std::mem::replace(slot, placeholder);
    if !taken.is_allocated() {
        taken = pool_acquire(pool, taken.width, taken.height, taken.format(), need_zero);
    }
    Some(taken)
}

fn put_compute_target(
    target: Target,
    mut dst: Mip,
    textures: &mut [TextureBuf],
    image_out: &mut Option<&mut TextureBuf>,
) -> Option<()> {
    dst.dirty = true;
    match target {
        Target::Texture(i, mip) => *textures.get_mut(i)?.mips.get_mut(mip as usize)? = dst,
        Target::Image => *image_out.as_mut()?.mips.first_mut()? = dst,
        Target::Frame => return None,
    }
    Some(())
}

fn run_compute(
    step: &Step,
    frame: Option<&FrameBuf>,
    textures: &mut [TextureBuf],
    images: &[TextureBuf],
    mut image_out: Option<&mut TextureBuf>,
    pool: &mut Vec<Mip>,
) -> Option<()> {
    let StepKind::Compute { workgroups } = step.kind else {
        return None;
    };
    ensure_step_inputs(step, textures, pool);
    let mut dst = take_compute_target(step.target, textures, &mut image_out, pool, false)?;
    let target_dims = [dst.width, dst.height];
    let max_x = ((workgroups[0] as usize) * 8).min(target_dims[0]);
    let max_y = ((workgroups[1] as usize) * 8).min(target_dims[1]);
    let prepare_clear = |dst: &mut Mip, wx: usize, wy: usize| {
        if dst.dirty && (wx < dst.width || wy < dst.height) {
            dst.clear();
        }
    };
    let result: Option<()> = (|| {
        match step.entry {
            10 => {
                let src = resolve_tex(&step.bindings[0], frame, textures, images)?;
                let p = resolve_uniform(&step.bindings[2])?;
                let lim_x = (p[2] as usize).min(max_x);
                let lim_y = (p[3] as usize).min(max_y);
                prepare_clear(&mut dst, lim_x, lim_y);
                let cpx = p[4];
                let u0 = [p[0], p[1]];
                let dims = src.dims();
                let size = [dims[0] as f32, dims[1] as f32];
                let corner = [p[9], p[10]];
                let low = [(u0[0] * cpx).max(0.) + 0.5, (u0[1] * cpx).max(0.) + 0.5];
                let hi = [p[6] - 0.5, p[7] - 0.5];
                let o = if cpx == 3. { 0.816_496_55 } else { 0.25 * cpx };
                let oy = if p[8] > 0.5 { -o } else { o };
                let box4 = p[5] >= 0.5;
                let effort = if box4 { 16 } else { 6 };
                let sample_row_y = |uy: f32, h: usize| -> (usize, usize, f32) {
                    let v = uy.clamp(0., 1.) * h as f32 - 0.5;
                    let iy = v.floor() as i32;
                    let fy = v - iy as f32;
                    let hm = h as i32 - 1;
                    (iy.clamp(0, hm) as usize, (iy + 1).clamp(0, hm) as usize, fy)
                };
                match src {
                    TexRef::Frame(f) => {
                        let fh = f.full[1];
                        let row_y = |uy: f32| -> (i32, i32, f32) {
                            let v = uy.clamp(0., 1.) * fh as f32 - 0.5;
                            let iy = v.floor() as i32;
                            let fy = v - iy as f32;
                            let hm = fh as i32 - 1;
                            (iy.clamp(0, hm), (iy + 1).clamp(0, hm), fy)
                        };
                        let n_workers = lens_workers(lim_x * lim_y * effort, lim_y);
                        let per = strip_rows(lim_y, n_workers, 4);
                        let width = dst.width;
                        match &mut dst.data {
                            MipData::Rgba8(out_b) => {
                                par_strips(
                                    out_b[..lim_y * width * 4].chunks_mut(per * width * 4).enumerate(),
                                    n_workers,
                                    |(ci, chunk)| {
                                        let y_base = ci * per;
                                        for (ly, row) in chunk.chunks_exact_mut(width * 4).enumerate() {
                                            let y = y_base + ly;
                                            let py = u0[1] * cpx + 0.5 * cpx + cpx * y as f32;
                                            if !box4 {
                                                let uy = (py.max(low[1]).min(hi[1]) - corner[1]) / size[1];
                                                let (y0, y1, fy) = row_y(uy);
                                                for (x, out) in row[..lim_x * 4].as_chunks_mut::<4>().0.iter_mut().enumerate() {
                                                    let px = u0[0] * cpx + 0.5 * cpx + cpx * x as f32;
                                                    let ux = (px.max(low[0]).min(hi[0]) - corner[0]) / size[0];
                                                    let v = f.sample_linear_row(ux, y0, y1, fy);
                                                    *out = [to_u8(v[0]), to_u8(v[1]), to_u8(v[2]), to_u8(v[3])];
                                                }
                                            } else {
                                                let by = py - corner[1];
                                                let (yp0, yp1, fyp) = row_y((by + oy) / size[1]);
                                                let (ym0, ym1, fym) = row_y((by - oy) / size[1]);
                                                for (x, out) in row[..lim_x * 4].as_chunks_mut::<4>().0.iter_mut().enumerate() {
                                                    let px = u0[0] * cpx + 0.5 * cpx + cpx * x as f32;
                                                    let bx = px - corner[0];
                                                    let uxm = (bx - o) / size[0];
                                                    let uxp = (bx + o) / size[0];
                                                    let a = f.sample_linear_row(uxm, yp0, yp1, fyp);
                                                    let b = f.sample_linear_row(uxp, yp0, yp1, fyp);
                                                    let c = f.sample_linear_row(uxm, ym0, ym1, fym);
                                                    let d = f.sample_linear_row(uxp, ym0, ym1, fym);
                                                    let v = scale4(add4(add4(a, b), add4(c, d)), 0.25);
                                                    *out = [to_u8(v[0]), to_u8(v[1]), to_u8(v[2]), to_u8(v[3])];
                                                }
                                            }
                                        }
                                    },
                                );
                            }
                            MipData::Rgba16F(out_f) => {
                                par_strips(
                                    out_f[..lim_y * width * 4].chunks_mut(per * width * 4).enumerate(),
                                    n_workers,
                                    |(ci, chunk)| {
                                        let y_base = ci * per;
                                        for (ly, row) in chunk.chunks_exact_mut(width * 4).enumerate() {
                                            let y = y_base + ly;
                                            let py = u0[1] * cpx + 0.5 * cpx + cpx * y as f32;
                                            if !box4 {
                                                let uy = (py.max(low[1]).min(hi[1]) - corner[1]) / size[1];
                                                let (y0, y1, fy) = row_y(uy);
                                                for (x, out) in row[..lim_x * 4].as_chunks_mut::<4>().0.iter_mut().enumerate() {
                                                    let px = u0[0] * cpx + 0.5 * cpx + cpx * x as f32;
                                                    let ux = (px.max(low[0]).min(hi[0]) - corner[0]) / size[0];
                                                    let v = f.sample_linear_row(ux, y0, y1, fy);
                                                    *out = [half_round(v[0]), half_round(v[1]), half_round(v[2]), half_round(v[3])];
                                                }
                                            } else {
                                                let by = py - corner[1];
                                                let (yp0, yp1, fyp) = row_y((by + oy) / size[1]);
                                                let (ym0, ym1, fym) = row_y((by - oy) / size[1]);
                                                for (x, out) in row[..lim_x * 4].as_chunks_mut::<4>().0.iter_mut().enumerate() {
                                                    let px = u0[0] * cpx + 0.5 * cpx + cpx * x as f32;
                                                    let bx = px - corner[0];
                                                    let uxm = (bx - o) / size[0];
                                                    let uxp = (bx + o) / size[0];
                                                    let a = f.sample_linear_row(uxm, yp0, yp1, fyp);
                                                    let b = f.sample_linear_row(uxp, yp0, yp1, fyp);
                                                    let c = f.sample_linear_row(uxm, ym0, ym1, fym);
                                                    let d = f.sample_linear_row(uxp, ym0, ym1, fym);
                                                    let v = scale4(add4(add4(a, b), add4(c, d)), 0.25);
                                                    *out = [half_round(v[0]), half_round(v[1]), half_round(v[2]), half_round(v[3])];
                                                }
                                            }
                                        }
                                    },
                                );
                            }
                            _ => {
                                write_mip_rows(&mut dst, lim_x, lim_y, effort, |x, y| {
                                    let py = u0[1] * cpx + 0.5 * cpx + cpx * y as f32;
                                    let px = u0[0] * cpx + 0.5 * cpx + cpx * x as f32;
                                    if !box4 {
                                        let q = [
                                            (px.max(low[0]).min(hi[0]) - corner[0]) / size[0],
                                            (py.max(low[1]).min(hi[1]) - corner[1]) / size[1],
                                        ];
                                        src.sample_level(q, 0.)
                                    } else {
                                        let bx = px - corner[0];
                                        let by = py - corner[1];
                                        let a = src.sample_level([(bx - o) / size[0], (by + oy) / size[1]], 0.);
                                        let b = src.sample_level([(bx + o) / size[0], (by + oy) / size[1]], 0.);
                                        let c = src.sample_level([(bx - o) / size[0], (by - oy) / size[1]], 0.);
                                        let d = src.sample_level([(bx + o) / size[0], (by - oy) / size[1]], 0.);
                                        scale4(add4(add4(a, b), add4(c, d)), 0.25)
                                    }
                                });
                            }
                        }
                    }
                    TexRef::Texture(t) => {
                        let m = &t.mips[0];
                        let mh = m.height;
                        write_mip_rows(&mut dst, lim_x, lim_y, effort, |x, y| {
                            let py = u0[1] * cpx + 0.5 * cpx + cpx * y as f32;
                            let px = u0[0] * cpx + 0.5 * cpx + cpx * x as f32;
                            if !box4 {
                                let (y0, y1, fy) = sample_row_y((py.max(low[1]).min(hi[1]) - corner[1]) / size[1], mh);
                                m.sample_linear_row((px.max(low[0]).min(hi[0]) - corner[0]) / size[0], y0, y1, fy)
                            } else {
                                let bx = px - corner[0];
                                let by = py - corner[1];
                                let (yp0, yp1, fyp) = sample_row_y((by + oy) / size[1], mh);
                                let (ym0, ym1, fym) = sample_row_y((by - oy) / size[1], mh);
                                let uxm = (bx - o) / size[0];
                                let uxp = (bx + o) / size[0];
                                let a = m.sample_linear_row(uxm, yp0, yp1, fyp);
                                let b = m.sample_linear_row(uxp, yp0, yp1, fyp);
                                let c = m.sample_linear_row(uxm, ym0, ym1, fym);
                                let d = m.sample_linear_row(uxp, ym0, ym1, fym);
                                scale4(add4(add4(a, b), add4(c, d)), 0.25)
                            }
                        });
                    }
                    TexRef::Mip(m) => {
                        let mh = m.height;
                        write_mip_rows(&mut dst, lim_x, lim_y, effort, |x, y| {
                            let py = u0[1] * cpx + 0.5 * cpx + cpx * y as f32;
                            let px = u0[0] * cpx + 0.5 * cpx + cpx * x as f32;
                            if !box4 {
                                let (y0, y1, fy) = sample_row_y((py.max(low[1]).min(hi[1]) - corner[1]) / size[1], mh);
                                m.sample_linear_row((px.max(low[0]).min(hi[0]) - corner[0]) / size[0], y0, y1, fy)
                            } else {
                                let bx = px - corner[0];
                                let by = py - corner[1];
                                let (yp0, yp1, fyp) = sample_row_y((by + oy) / size[1], mh);
                                let (ym0, ym1, fym) = sample_row_y((by - oy) / size[1], mh);
                                let uxm = (bx - o) / size[0];
                                let uxp = (bx + o) / size[0];
                                let a = m.sample_linear_row(uxm, yp0, yp1, fyp);
                                let b = m.sample_linear_row(uxp, yp0, yp1, fyp);
                                let c = m.sample_linear_row(uxm, ym0, ym1, fym);
                                let d = m.sample_linear_row(uxp, ym0, ym1, fym);
                                scale4(add4(add4(a, b), add4(c, d)), 0.25)
                            }
                        });
                    }
                }
            }
            11 | 12 => {
                let src = resolve_tex(&step.bindings[0], frame, textures, images)?;
                let p = resolve_uniform(&step.bindings[2])?;
                let (p0, p1) = (p[0] as i32, p[1] as i32);
                let (hi_x, hi_y) = (p[2] as i32, p[3] as i32);
                let (w, h) = (p[4] as i32, p[5] as i32);
                let mode = p[6] as i32;
                let flip = p[7] as i32 != 0;
                let src_h = p[8] as i32;
                let fetch = |tx: i32, ty: i32| -> [f32; 4] {
                    let (qx, qy) = (tx.wrapping_add(p0), ty.wrapping_add(p1));
                    if mode == 0 && (qx < 0 || qy < 0 || qx > hi_x || qy > hi_y) {
                        return [0.; 4];
                    }
                    let at_x = if mode == 2 {
                        let lx = qx.wrapping_abs();
                        (if lx > hi_x {
                            hi_x.wrapping_mul(2).wrapping_sub(lx)
                        } else {
                            lx
                        })
                        .max(0)
                        .min(hi_x)
                    } else {
                        qx.max(0).min(hi_x)
                    };
                    let at_y = if mode == 2 {
                        let ly = qy.wrapping_abs();
                        (if ly > hi_y {
                            hi_y.wrapping_mul(2).wrapping_sub(ly)
                        } else {
                            ly
                        })
                        .max(0)
                        .min(hi_y)
                    } else {
                        qy.max(0).min(hi_y)
                    };
                    let sy = if flip {
                        src_h.wrapping_sub(1).wrapping_sub(at_y)
                    } else {
                        at_y
                    };
                    src.load(at_x, sy)
                };
                let lim_x = (w.max(0) as usize).min(max_x);
                let lim_y = (h.max(0) as usize).min(max_y);
                prepare_clear(&mut dst, lim_x, lim_y);
                if step.entry == 11 {
                    write_mip_rows(&mut dst, lim_x, lim_y, 4, |x, y| {
                        let sy = if flip {
                            h.wrapping_sub(1).wrapping_sub(y as i32)
                        } else {
                            y as i32
                        };
                        fetch(x as i32, sy)
                    });
                } else {
                    const RINGS: [[i32; 2]; 12] = [
                        [-1, 0], [0, -1], [1, 0], [0, 1],
                        [1, -1], [-1, -1], [-1, 1], [1, 1],
                        [-2, 0], [0, -2], [2, 0], [0, 2],
                    ];
                    let box_tap = |sx: i32, sy: i32| {
                        let (tx, ty) = (sx.wrapping_mul(2), sy.wrapping_mul(2));
                        scale4(
                            add4(
                                add4(
                                    add4(fetch(tx, ty.wrapping_add(1)), fetch(tx.wrapping_add(1), ty.wrapping_add(1))),
                                    fetch(tx.wrapping_add(1), ty),
                                ),
                                fetch(tx, ty),
                            ),
                            0.25,
                        )
                    };
                    let bw = lim_x + 4;
                    let bh = lim_y + 4;
                    let mut boxes = vec![[0.0f32; 4]; bw * bh];
                    let bw_workers = lens_workers(bw * bh * 8, bh);
                    let bw_per = strip_rows(bh, bw_workers, 4);
                    par_strips(
                        boxes.chunks_mut(bw_per * bw).enumerate(),
                        bw_workers,
                        |(ci, chunk)| {
                            let by0 = ci * bw_per;
                            for (ly, row) in chunk.chunks_exact_mut(bw).enumerate() {
                                let sy = (by0 + ly) as i32 - 2;
                                for (bx, slot) in row.iter_mut().enumerate() {
                                    *slot = box_tap(bx as i32 - 2, sy);
                                }
                            }
                        },
                    );
                    let taps = if w > 0 { 12 } else { 0 };
                    write_mip_rows(&mut dst, lim_x, lim_y, 16, |x, y| {
                        let sy = if flip {
                            h.wrapping_sub(1).wrapping_sub(y as i32)
                        } else {
                            y as i32
                        };
                        let sx = x as i32;
                        let at = |qx: i32, qy: i32| {
                            if qx >= -2 && qy >= -2 && qx < lim_x as i32 + 2 && qy < lim_y as i32 + 2 {
                                boxes[(qy + 2) as usize * bw + (qx + 2) as usize]
                            } else {
                                box_tap(qx, qy)
                            }
                        };
                        let mut rings = [[0.0f32; 4]; 3];
                        for (i, &[ox, oy]) in RINGS[..taps].iter().enumerate() {
                            rings[i >> 2] = add4(rings[i >> 2], at(sx.wrapping_add(ox), sy.wrapping_add(oy)));
                        }
                        diamond(at(sx, sy), rings[0], rings[1], rings[2])
                    });
                }
            }
            13 => {
                let src = resolve_tex(&step.bindings[0], frame, textures, images)?;
                let p = resolve_uniform(&step.bindings[2])?;
                let lim_x = (p[0] as usize).min(max_x);
                let lim_y = (p[1] as usize).min(max_y);
                prepare_clear(&mut dst, lim_x, lim_y);
                let flip = p[4] > 0.5;
                let src_mip = match src {
                    TexRef::Texture(t) => Some(&t.mips[0]),
                    TexRef::Mip(m) => Some(m),
                    TexRef::Frame(_) => None,
                };
                if let Some(m) = src_mip {
                    let width = dst.width;
                    let n_workers = lens_workers(lim_x * lim_y * 32, lim_y);
                    let per = strip_rows(lim_y, n_workers, 4);
                    match &mut dst.data {
                        MipData::Rgba8(b) => {
                            par_strips(
                                b[..lim_y * width * 4].chunks_mut(per * width * 4).enumerate(),
                                n_workers,
                                |(ci, chunk)| {
                                    let y_base = ci * per;
                                    for (ly, row) in chunk.chunks_exact_mut(width * 4).enumerate() {
                                        let pixels = row[..lim_x * 4].as_chunks_mut::<4>().0;
                                        eval_entry13_row(m, p, flip, lim_x, y_base + ly, |x, v| {
                                            pixels[x] = [to_u8(v[0]), to_u8(v[1]), to_u8(v[2]), to_u8(v[3])];
                                        });
                                    }
                                },
                            );
                        }
                        MipData::Rgba16F(f) => {
                            par_strips(
                                f[..lim_y * width * 4].chunks_mut(per * width * 4).enumerate(),
                                n_workers,
                                |(ci, chunk)| {
                                    let y_base = ci * per;
                                    for (ly, row) in chunk.chunks_exact_mut(width * 4).enumerate() {
                                        let pixels = row[..lim_x * 4].as_chunks_mut::<4>().0;
                                        eval_entry13_row(m, p, flip, lim_x, y_base + ly, |x, v| {
                                            pixels[x] = [
                                                half_round(v[0]),
                                                half_round(v[1]),
                                                half_round(v[2]),
                                                half_round(v[3]),
                                            ];
                                        });
                                    }
                                },
                            );
                        }
                        _ => {
                            write_mip_rows(&mut dst, lim_x, lim_y, 32, |x, y| {
                                let gy = if flip { p[1] - 1. - y as f32 } else { y as f32 };
                                let by = p[3] * (gy + 0.5);
                                let bx = p[2] * (x as f32 + 0.5);
                                let tap = |ox: f32, oy: f32| {
                                    let ux = bx + ox * p[2];
                                    let mut uy = by + oy * p[3];
                                    if flip {
                                        uy = 1. - uy;
                                    }
                                    m.sample_linear([ux, uy])
                                };
                                let dg = add4(add4(add4(tap(1., -1.), tap(-1., -1.)), tap(-1., 1.)), tap(1., 1.));
                                let ax1 = add4(add4(add4(tap(-1., 0.), tap(0., -1.)), tap(1., 0.)), tap(0., 1.));
                                let ax2 = add4(add4(add4(tap(-2., 0.), tap(0., -2.)), tap(2., 0.)), tap(0., 2.));
                                diamond(tap(0., 0.), ax1, dg, ax2)
                            });
                        }
                    }
                } else {
                    write_mip_rows(&mut dst, lim_x, lim_y, 32, |x, y| {
                        let gy = if flip { p[1] - 1. - y as f32 } else { y as f32 };
                        let by = p[3] * (gy + 0.5);
                        let bx = p[2] * (x as f32 + 0.5);
                        let tap = |ox: f32, oy: f32| {
                            let ux = bx + ox * p[2];
                            let mut uy = by + oy * p[3];
                            if flip {
                                uy = 1. - uy;
                            }
                            src.sample_level([ux, uy], 0.)
                        };
                        let dg = add4(add4(add4(tap(1., -1.), tap(-1., -1.)), tap(-1., 1.)), tap(1., 1.));
                        let ax1 = add4(add4(add4(tap(-1., 0.), tap(0., -1.)), tap(1., 0.)), tap(0., 1.));
                        let ax2 = add4(add4(add4(tap(-2., 0.), tap(0., -2.)), tap(2., 0.)), tap(0., 2.));
                        diamond(tap(0., 0.), ax1, dg, ax2)
                    });
                }
            }
            14 => {
                let segments = resolve_storage(&step.bindings[0])?;
                let count = (segments[0] as usize).min((segments.len() / 4).saturating_sub(1));
                let pixel = segments[1];
                prepare_clear(&mut dst, max_x, max_y);
                let mut segs = Vec::with_capacity(count);
                let mut all_finite = pixel.is_finite() && pixel > 0.;
                for i in 1..=count {
                    let base = i * 4;
                    let (sx, sy, sz, sw) = (
                        segments[base],
                        segments[base + 1],
                        segments[base + 2],
                        segments[base + 3],
                    );
                    let ex = sz - sx;
                    let ey = sw - sy;
                    let denom = (ex * ex + ey * ey).max(1e-12);
                    if !(sx.is_finite()
                        && sy.is_finite()
                        && sz.is_finite()
                        && sw.is_finite()
                        && denom.is_finite())
                    {
                        all_finite = false;
                        break;
                    }
                    segs.push(PathSeg {
                        sx,
                        sy,
                        sw,
                        ex,
                        ey,
                        denom,
                        min_x: sx.min(sz),
                        max_x: sx.max(sz),
                        min_y: sy.min(sw),
                        max_y: sy.max(sw),
                    });
                }
                if all_finite && count > 16 && matches!(dst.data, MipData::R32F(_)) {
                    let mut nodes = Vec::with_capacity(count / 2 + 4);
                    build_bvh(&mut nodes, &mut segs, 0, count);
                    let mut row_counts = vec![0usize; max_y];
                    for s in &segs {
                        if s.sy == s.sw {
                            continue;
                        }
                        let y0 = ((s.min_y / pixel - 0.5).floor() as i64).clamp(0, max_y as i64) as usize;
                        let y1 = ((s.max_y / pixel - 0.5).ceil() as i64).clamp(-1, max_y as i64 - 1);
                        if y1 < y0 as i64 {
                            continue;
                        }
                        for (dy, count_slot) in row_counts[y0..=(y1 as usize)].iter_mut().enumerate() {
                            let py = ((y0 + dy) as f32 + 0.5) * pixel;
                            if (s.sy <= py) == (s.sw > py) {
                                *count_slot += 1;
                            }
                        }
                    }
                    let mut offsets = vec![0usize; max_y + 1];
                    for y in 0..max_y {
                        offsets[y + 1] = offsets[y] + row_counts[y];
                    }
                    let mut cursor = offsets[..max_y].to_vec();
                    let mut row_segs = vec![0u32; offsets[max_y]];
                    for (si, s) in segs.iter().enumerate() {
                        if s.sy == s.sw {
                            continue;
                        }
                        let y0 = ((s.min_y / pixel - 0.5).floor() as i64).clamp(0, max_y as i64) as usize;
                        let y1 = ((s.max_y / pixel - 0.5).ceil() as i64).clamp(-1, max_y as i64 - 1);
                        if y1 < y0 as i64 {
                            continue;
                        }
                        for y in y0..=(y1 as usize) {
                            let py = (y as f32 + 0.5) * pixel;
                            if (s.sy <= py) == (s.sw > py) {
                                row_segs[cursor[y]] = si as u32;
                                cursor[y] += 1;
                            }
                        }
                    }
                    let width = dst.width;
                    let n_workers = lens_workers(max_x * max_y * 24, max_y);
                    let per = strip_rows(max_y, n_workers, 4);
                    if let MipData::R32F(out_f) = &mut dst.data {
                        par_strips(
                            out_f[..max_y * width].chunks_mut(per * width).enumerate(),
                            n_workers,
                            |(ci, chunk)| {
                                let y0 = ci * per;
                                for (ly, row) in chunk.chunks_exact_mut(width).enumerate() {
                                    let y = y0 + ly;
                                    let py = (y as f32 + 0.5) * pixel;
                                    let crossing = &row_segs[offsets[y]..offsets[y + 1]];
                                    let mut last_seg = 0usize;
                                    for (x, out) in row[..max_x].iter_mut().enumerate() {
                                        let px = (x as f32 + 0.5) * pixel;
                                        let best = query_bvh(&nodes, &segs, px, py, &mut last_seg);
                                        let mut winding = 0i32;
                                        for &si in crossing {
                                            let s = &segs[si as usize];
                                            let side = s.ex * (py - s.sy) - s.ey * (px - s.sx);
                                            if s.sy <= py {
                                                if side > 0. {
                                                    winding += 1;
                                                }
                                            } else if side < 0. {
                                                winding -= 1;
                                            }
                                        }
                                        let d = best.sqrt();
                                        *out = if winding != 0 { -d } else { d };
                                    }
                                }
                            },
                        );
                    }
                } else {
                    write_mip_rows(&mut dst, max_x, max_y, (count.max(1) * 2).min(64), |x, y| {
                        let px = (x as f32 + 0.5) * pixel;
                        let py = (y as f32 + 0.5) * pixel;
                        let mut best = 1e30_f32;
                        let mut winding = 0i32;
                        for i in 1..=count {
                            let base = i * 4;
                            let (sx, sy, sz, sw) = (
                                segments[base],
                                segments[base + 1],
                                segments[base + 2],
                                segments[base + 3],
                            );
                            let (ex, ey) = (sz - sx, sw - sy);
                            let (wx, wy) = (px - sx, py - sy);
                            let t = saturate((wx * ex + wy * ey) / (ex * ex + ey * ey).max(1e-12));
                            let (qx, qy) = (wx - t * ex, wy - t * ey);
                            best = best.min(qx * qx + qy * qy);
                            let below = sy <= py;
                            if below == (sw > py) {
                                let side = ex * wy - ey * wx;
                                if below && side > 0. {
                                    winding += 1;
                                }
                                if !below && side < 0. {
                                    winding -= 1;
                                }
                            }
                        }
                        let d = best.sqrt();
                        [if winding != 0 { -d } else { d }, 0., 0., 1.]
                    });
                }
            }
            15 => {
                let p = resolve_uniform(&step.bindings[0])?;
                let in_a = resolve_tex(&step.bindings[2], frame, textures, images)?;
                let (dx, dy) = (p[0] as i32, p[1] as i32);
                let sigma = p[2];
                let radius = (sigma * 3.).ceil() as i32;
                let weights: Vec<f32> = (-radius..=radius)
                    .map(|k| (-0.5 * (k * k) as f32 / (sigma * sigma)).exp())
                    .collect();
                let total: f32 = weights.iter().sum();
                prepare_clear(&mut dst, max_x, max_y);
                let src_r32 = match in_a {
                    TexRef::Texture(t) => match &t.mips[0].data {
                        MipData::R32F(f) => Some((f.as_slice(), t.mips[0].width, t.mips[0].height)),
                        _ => None,
                    },
                    TexRef::Mip(m) => match &m.data {
                        MipData::R32F(f) => Some((f.as_slice(), m.width, m.height)),
                        _ => None,
                    },
                    TexRef::Frame(_) => None,
                };
                if let (Some((sf, sw, sh)), MipData::R32F(df)) = (src_r32, &mut dst.data) {
                    let dw = dst.width;
                    let n_workers = lens_workers(max_x * max_y * (weights.len() + 2), max_y);
                    let per = strip_rows(max_y, n_workers, 4);
                    if dy == 0 && dx == 1 {
                        par_strips(
                            df[..max_y * dw].chunks_mut(per * dw).enumerate(),
                            n_workers,
                            |(ci, chunk)| {
                                let y0 = ci * per;
                                let mut row_h = vec![0.0f32; sw];
                                let r = radius.max(0) as usize;
                                for (ly, out_row) in chunk.chunks_exact_mut(dw).enumerate() {
                                    let sy = ((y0 + ly) as i32).clamp(0, sh as i32 - 1) as usize;
                                    let srow = &sf[sy * sw..(sy + 1) * sw];
                                    for (dst_h, &val) in row_h.iter_mut().zip(srow) {
                                        *dst_h = half_round(val);
                                    }
                                    let wm1 = sw as i32 - 1;
                                    let mid_s = r.min(max_x);
                                    let mid_e = sw.saturating_sub(r).min(max_x).max(mid_s);
                                    for (x, out) in out_row[..mid_s].iter_mut().enumerate() {
                                        let xi = x as i32;
                                        let mut sum = 0.0f32;
                                        for (idx, k) in (-radius..=radius).enumerate() {
                                            let sx = xi.wrapping_add(k).clamp(0, wm1) as usize;
                                            sum += weights[idx] * row_h[sx];
                                        }
                                        *out = half_round(sum / total);
                                    }
                                    for (x, out) in out_row[mid_s..mid_e].iter_mut().enumerate() {
                                        let base = mid_s + x - r;
                                        let mut sum = 0.0f32;
                                        for (w, &s) in weights.iter().zip(&row_h[base..base + weights.len()]) {
                                            sum += w * s;
                                        }
                                        *out = half_round(sum / total);
                                    }
                                    for (x, out) in out_row[mid_e..max_x].iter_mut().enumerate() {
                                        let xi = (mid_e + x) as i32;
                                        let mut sum = 0.0f32;
                                        for (idx, k) in (-radius..=radius).enumerate() {
                                            let sx = xi.wrapping_add(k).clamp(0, wm1) as usize;
                                            sum += weights[idx] * row_h[sx];
                                        }
                                        *out = half_round(sum / total);
                                    }
                                }
                            },
                        );
                    } else if dx == 0 && dy == 1 {
                        par_strips(
                            df[..max_y * dw].chunks_mut(per * dw).enumerate(),
                            n_workers,
                            |(ci, chunk)| {
                                let y0 = ci * per;
                                let wm1 = sw as i32 - 1;
                                let hm1 = sh as i32 - 1;
                                let chunk_rows = chunk.len() / dw;
                                let copy_len = max_x.min(sw);
                                let mut row_sum = vec![0.0f32; max_x];
                                let no_wrap = radius > 0
                                    && sw > 0
                                    && sh > 0
                                    && copy_len > 0
                                    && chunk_rows > 0
                                    && (y0 as i64) - (radius as i64) >= i32::MIN as i64
                                    && ((y0 + chunk_rows - 1) as i64) + (radius as i64) <= i32::MAX as i64;
                                if no_wrap {
                                    let win_len = (radius as usize).saturating_mul(2).saturating_add(1);
                                    let first_sy = ((y0 as i64) - (radius as i64)).clamp(0, hm1 as i64) as usize;
                                    let last_sy = (((y0 + chunk_rows - 1) as i64) + (radius as i64)).clamp(0, hm1 as i64) as usize;
                                    let ring_len = win_len.min(last_sy - first_sy + 1);
                                    let mut ring = vec![0.0f32; ring_len * copy_len];
                                    let mut filled_next = first_sy;
                                    let mut write_slot = 0usize;
                                    let mut base_sy = first_sy;
                                    let mut base_slot = 0usize;
                                    let extend_right = max_x > sw;
                                    for (ly, out_row) in chunk.chunks_exact_mut(dw).enumerate() {
                                        let yi = (y0 + ly) as i32;
                                        let win_lo = (yi - radius).clamp(0, hm1) as usize;
                                        let win_hi = (yi + radius).clamp(0, hm1) as usize;
                                        while base_sy < win_lo {
                                            base_sy += 1;
                                            base_slot += 1;
                                            if base_slot == ring_len {
                                                base_slot = 0;
                                            }
                                        }
                                        while filled_next <= win_hi {
                                            let srow = &sf[filled_next * sw..filled_next * sw + copy_len];
                                            let dst_r = &mut ring[write_slot * copy_len..(write_slot + 1) * copy_len];
                                            for (dst_h, &val) in dst_r.iter_mut().zip(srow) {
                                                *dst_h = half_round(val);
                                            }
                                            write_slot += 1;
                                            if write_slot == ring_len {
                                                write_slot = 0;
                                            }
                                            filled_next += 1;
                                        }
                                        row_sum.fill(0.);
                                        for (idx, k) in (-radius..=radius).enumerate() {
                                            let w = weights[idx];
                                            let sy = (yi + k).clamp(0, hm1) as usize;
                                            let mut slot = base_slot + (sy - base_sy);
                                            if slot >= ring_len {
                                                slot -= ring_len;
                                            }
                                            let srow = &ring[slot * copy_len..(slot + 1) * copy_len];
                                            for (acc, &s) in row_sum[..copy_len].iter_mut().zip(srow) {
                                                *acc += w * s;
                                            }
                                            if extend_right {
                                                let last = srow[copy_len - 1];
                                                for acc in &mut row_sum[sw..max_x] {
                                                    *acc += w * last;
                                                }
                                            }
                                        }
                                        for (out, &sum) in out_row[..max_x].iter_mut().zip(&row_sum) {
                                            *out = half_round(sum / total);
                                        }
                                    }
                                } else {
                                    for (ly, out_row) in chunk.chunks_exact_mut(dw).enumerate() {
                                        let yi = (y0 + ly) as i32;
                                        row_sum.fill(0.);
                                        for (idx, k) in (-radius..=radius).enumerate() {
                                            let w = weights[idx];
                                            let sy = yi.wrapping_add(k).clamp(0, hm1) as usize;
                                            let srow = &sf[sy * sw..(sy + 1) * sw];
                                            for (acc, &v) in row_sum[..copy_len].iter_mut().zip(&srow[..copy_len]) {
                                                *acc += w * half_round(v);
                                            }
                                            if max_x > sw {
                                                let last = half_round(srow[wm1 as usize]);
                                                for acc in &mut row_sum[sw..max_x] {
                                                    *acc += w * last;
                                                }
                                            }
                                        }
                                        for (out, &sum) in out_row[..max_x].iter_mut().zip(&row_sum) {
                                            *out = half_round(sum / total);
                                        }
                                    }
                                }
                            },
                        );
                    } else {
                        let wm1 = sw as i32 - 1;
                        let hm1 = sh as i32 - 1;
                        par_strips(
                            df[..max_y * dw].chunks_mut(per * dw).enumerate(),
                            n_workers,
                            |(ci, chunk)| {
                                let y0 = ci * per;
                                for (ly, out_row) in chunk.chunks_exact_mut(dw).enumerate() {
                                    let yi = (y0 + ly) as i32;
                                    for (x, out) in out_row[..max_x].iter_mut().enumerate() {
                                        let xi = x as i32;
                                        let mut sum = 0.0f32;
                                        for (idx, k) in (-radius..=radius).enumerate() {
                                            let sx = xi.wrapping_add(dx.wrapping_mul(k)).clamp(0, wm1) as usize;
                                            let sy = yi.wrapping_add(dy.wrapping_mul(k)).clamp(0, hm1) as usize;
                                            sum += weights[idx] * half_round(sf[sy * sw + sx]);
                                        }
                                        *out = half_round(sum / total);
                                    }
                                }
                            },
                        );
                    }
                } else {
                    write_mip_rows(&mut dst, max_x, max_y, weights.len() + 2, |x, y| {
                        let mut sum = 0.0f32;
                        for (idx, k) in (-radius..=radius).enumerate() {
                            let sx = (x as i32).wrapping_add(dx.wrapping_mul(k));
                            let sy = (y as i32).wrapping_add(dy.wrapping_mul(k));
                            let s = half_round(in_a.load_clamped(sx, sy)[0]);
                            sum += weights[idx] * s;
                        }
                        [half_round(sum / total), 0., 0., 1.]
                    });
                }
            }
            16 => {
                let p = resolve_uniform(&step.bindings[0])?;
                let in_a = resolve_tex(&step.bindings[2], frame, textures, images)?;
                let in_b = resolve_tex(&step.bindings[3], frame, textures, images)?;
                let (zero, one) = (p[0], p[1]);
                prepare_clear(&mut dst, max_x, max_y);
                write_mip_rows(&mut dst, max_x, max_y, 8, |x, y| {
                    let xi = x as i32;
                    let yi = y as i32;
                    let n = unit([
                        in_b.load_clamped(xi + 1, yi)[0] - in_b.load_clamped(xi - 1, yi)[0],
                        in_b.load_clamped(xi, yi - 1)[0] - in_b.load_clamped(xi, yi + 1)[0],
                    ]);
                    let d = zero
                        + half_round(saturate((zero - in_a.load_clamped(xi, yi)[0]) / (zero - one)))
                            * (one - zero);
                    [half_round(d), half_round(n[0]), half_round(n[1]), 1.]
                });
            }
            17 => {
                let p = resolve_uniform(&step.bindings[0])?;
                let arg = [p[4], p[5], p[6], p[7]];
                let arg2 = [p[8], p[9], p[10]];
                prepare_clear(&mut dst, max_x, max_y);
                write_mip_rows(&mut dst, max_x, max_y, 16, |x, y| {
                    let qy = p[1] - (y as f32 + 0.5) * p[2];
                    let qx = p[0] + (x as f32 + 0.5) * p[2];
                    let q = [qx, qy];
                    let r = supercircle_sdf([qx.abs(), qy.abs()], [arg[0], arg[1]], arg2[2], [arg2[0], arg2[1]]);
                    let sg = signs(q);
                    let oval = unit([qx, arg[0] * qy / arg[1]]);
                    let n = unit(mix2([r[1] * sg[0], r[2] * sg[1]], oval, arg[3]));
                    [half_round(r[0]), half_round(n[0]), half_round(n[1]), 1.]
                });
            }
            18 => {
                let p = resolve_uniform(&step.bindings[0])?;
                prepare_clear(&mut dst, max_x, max_y);
                if max_x == dst.width && max_y == dst.height {
                    match &mut dst.data {
                        MipData::Rgba16F(f) => {
                            let val = [half_round(p[0]), 0., 0., 0.];
                            for px in f.as_chunks_mut::<4>().0 {
                                *px = val;
                            }
                        }
                        MipData::Rgba8(b) => {
                            let val = [to_u8(p[0]), 0, 0, 0];
                            for px in b.as_chunks_mut::<4>().0 {
                                *px = val;
                            }
                        }
                        MipData::R32F(f) => f.fill(p[0]),
                        MipData::R8(b) => b.fill(to_u8(p[0])),
                    }
                } else {
                    write_mip_rows(&mut dst, max_x, max_y, 2, |_, _| [p[0], 0., 0., 0.]);
                }
            }
            19 => {
                let p = resolve_uniform(&step.bindings[0])?;
                let in_a = resolve_tex(&step.bindings[2], frame, textures, images)?;
                let in_b = resolve_tex(&step.bindings[3], frame, textures, images)?;
                let (ox, oy) = (p[0] as i32, p[1] as i32);
                let (smooth, clamp) = (p[2], p[3]);
                let b_dims = in_b.dims();
                prepare_clear(&mut dst, max_x, max_y);
                write_mip_rows(&mut dst, max_x, max_y, 8, |x, y| {
                    let qx = (x as i32).wrapping_sub(ox);
                    let qy = (y as i32).wrapping_sub(oy);
                    let mut a = in_a.load(x as i32, y as i32);
                    if qx >= 0 && qy >= 0 && qx < b_dims[0] as i32 && qy < b_dims[1] as i32 {
                        let e = in_b.load(qx, qy);
                        let db = e[0].min(clamp);
                        if a[3] <= 0. {
                            a = [db, e[1], e[2], 1.];
                        } else {
                            let k = smooth * saturate(0.5 - 0.5 * (a[1] * e[1] + a[2] * e[2]));
                            let h = if k > 0. {
                                saturate(0.5 + 0.5 * (db - a[0]) / k)
                            } else if a[0] <= db {
                                1.
                            } else {
                                0.
                            };
                            let d = mix(db, a[0], h) - k * h * (1. - h);
                            let nx = mix(e[1], a[1], h);
                            let ny = mix(e[2], a[2], h);
                            a = [half_round(d), half_round(nx), half_round(ny), 1.];
                        }
                    }
                    a
                });
            }
            20 => {
                let in_a = resolve_tex(&step.bindings[2], frame, textures, images)?;
                let a_dims = in_a.dims();
                prepare_clear(&mut dst, max_x, max_y);
                write_mip_rows(&mut dst, max_x, max_y, 4, |x, y| {
                    let ax = x as i32 - 1;
                    let ay = y as i32 - 1;
                    if ax >= 0 && ay >= 0 && ax < a_dims[0] as i32 && ay < a_dims[1] as i32 {
                        in_a.load(ax, ay)
                    } else {
                        [0.; 4]
                    }
                });
            }
            23 => {
                let p = resolve_uniform(&step.bindings[0])?;
                let mask = resolve_tex(&step.bindings[2], frame, textures, images)?;
                prepare_clear(&mut dst, max_x, max_y);
                let mask_r8 = match mask {
                    TexRef::Texture(t) => match &t.mips[0].data {
                        MipData::R8(b) => Some((b.as_slice(), t.mips[0].width, t.mips[0].height)),
                        _ => None,
                    },
                    TexRef::Mip(m) => match &m.data {
                        MipData::R8(b) => Some((b.as_slice(), m.width, m.height)),
                        _ => None,
                    },
                    TexRef::Frame(_) => None,
                };
                if let (Some((mb, mw, mh)), MipData::Rgba8(db)) = (mask_r8, &mut dst.data) {
                    let table = r8_half();
                    let thresh = p[0];
                    let dw = dst.width;
                    let n_workers = lens_workers(max_x * max_y * 8, max_y);
                    let per = strip_rows(max_y, n_workers, 4);
                    let at = |x: i32, y: i32| -> f32 {
                        if x < 0 || y < 0 || x >= mw as i32 || y >= mh as i32 {
                            0.
                        } else {
                            table[usize::from(mb[y as usize * mw + x as usize])]
                        }
                    };
                    par_strips(
                        db[..max_y * dw * 4].chunks_mut(per * dw * 4).enumerate(),
                        n_workers,
                        |(ci, chunk)| {
                            let y0 = ci * per;
                            for (ly, row) in chunk.chunks_exact_mut(dw * 4).enumerate() {
                                let y = y0 + ly;
                                let yi = y as i32;
                                for (x, out) in row[..max_x * 4].as_chunks_mut::<4>().0.iter_mut().enumerate() {
                                    let xi = x as i32;
                                    let c = at(xi, yi);
                                    let low = at(xi - 1, yi)
                                        .min(at(xi + 1, yi))
                                        .min(at(xi, yi - 1).min(at(xi, yi + 1)));
                                    if low <= thresh && c > thresh {
                                        let sx = x as u32;
                                        let sy = y as u32;
                                        *out = [
                                            (sx & 255) as u8,
                                            (sx >> 8).min(255) as u8,
                                            (sy & 255) as u8,
                                            (sy >> 8).min(255) as u8,
                                        ];
                                    } else {
                                        *out = [0; 4];
                                    }
                                }
                            }
                        },
                    );
                } else {
                    write_mip_rows(&mut dst, max_x, max_y, 8, |x, y| {
                        let xi = x as i32;
                        let yi = y as i32;
                        let c = flood_alpha(mask, xi, yi);
                        let low = flood_alpha(mask, xi - 1, yi)
                            .min(flood_alpha(mask, xi + 1, yi))
                            .min(flood_alpha(mask, xi, yi - 1).min(flood_alpha(mask, xi, yi + 1)));
                        let seed = if low <= p[0] && c > p[0] {
                            [x as u32, y as u32]
                        } else {
                            [0, 0]
                        };
                        flood_pack(seed)
                    });
                }
            }
            24 => {
                let p = resolve_uniform(&step.bindings[0])?;
                let mask = resolve_tex(&step.bindings[2], frame, textures, images)?;
                let seeds = resolve_tex(&step.bindings[3], frame, textures, images)?;
                let jump = p[0] as i32;
                let thresh = p[1];
                prepare_clear(&mut dst, max_x, max_y);
                let mask_r8 = match mask {
                    TexRef::Texture(t) => match &t.mips[0].data {
                        MipData::R8(b) => Some((b.as_slice(), t.mips[0].width, t.mips[0].height)),
                        _ => None,
                    },
                    TexRef::Mip(m) => match &m.data {
                        MipData::R8(b) => Some((b.as_slice(), m.width, m.height)),
                        _ => None,
                    },
                    TexRef::Frame(_) => None,
                };
                let seeds_u8 = match seeds {
                    TexRef::Texture(t) => match &t.mips[0].data {
                        MipData::Rgba8(b) => Some((b.as_slice(), t.mips[0].width, t.mips[0].height)),
                        _ => None,
                    },
                    TexRef::Mip(m) => match &m.data {
                        MipData::Rgba8(b) => Some((b.as_slice(), m.width, m.height)),
                        _ => None,
                    },
                    TexRef::Frame(_) => None,
                };
                if let (Some((mb, mw, mh)), Some((sb, sw, sh)), MipData::Rgba8(db)) =
                    (mask_r8, seeds_u8, &mut dst.data)
                {
                    let table = r8_half();
                    let dw = dst.width;
                    let n_workers = lens_workers(max_x * max_y * 24, max_y);
                    let per = strip_rows(max_y, n_workers, 4);
                    let alpha_at = |x: i32, y: i32| -> f32 {
                        if x < 0 || y < 0 || x >= mw as i32 || y >= mh as i32 {
                            0.
                        } else {
                            table[usize::from(mb[y as usize * mw + x as usize])]
                        }
                    };
                    let sb_px = sb.as_chunks::<4>().0;
                    let swi = sw as i32;
                    let shi = sh as i32;
                    par_strips(
                        db[..max_y * dw * 4].chunks_mut(per * dw * 4).enumerate(),
                        n_workers,
                        |(ci, chunk)| {
                            let y0 = ci * per;
                            for (ly, row) in chunk.chunks_exact_mut(dw * 4).enumerate() {
                                let y = y0 + ly;
                                let yi = y as i32;
                                let y_offs = [yi.wrapping_sub(jump), yi, yi.wrapping_add(jump)];
                                let sb_rows: [Option<&[[u8; 4]]>; 3] = std::array::from_fn(|k| {
                                    let sy_q = y_offs[k];
                                    (sy_q >= 0 && sy_q < shi).then(|| {
                                        let r0 = sy_q as usize * sw;
                                        &sb_px[r0..r0 + sw]
                                    })
                                });
                                let m_row = (y < mh).then(|| &mb[y * mw..(y + 1) * mw]);
                                for (x, out) in row[..max_x * 4].as_chunks_mut::<4>().0.iter_mut().enumerate() {
                                    let xi = x as i32;
                                    let inside = m_row
                                        .and_then(|r| r.get(x))
                                        .is_some_and(|&v| table[usize::from(v)] > thresh);
                                    let mut best = 1e30_f32;
                                    let mut best_sq = f32::INFINITY;
                                    let mut best_bytes = [0u8; 4];
                                    let x_offs = [xi.wrapping_sub(jump), xi, xi.wrapping_add(jump)];
                                    for &sx_q in &x_offs {
                                        if sx_q < 0 || sx_q >= swi {
                                            continue;
                                        }
                                        let sx_u = sx_q as usize;
                                        for sb_row in sb_rows.iter().flatten() {
                                            let p = sb_row[sx_u];
                                            if (p[0] | p[1]) == 0 {
                                                continue;
                                            }
                                            let s0 = u32::from(p[0]) + (u32::from(p[1]) << 8);
                                            let s1 = u32::from(p[2]) + (u32::from(p[3]) << 8);
                                            let dx = xi as f32 - s0 as f32;
                                            let dy = yi as f32 - s1 as f32;
                                            let d2 = dx * dx + dy * dy;
                                            if d2 > best_sq {
                                                continue;
                                            }
                                            let a = alpha_at(s0 as i32, s1 as i32);
                                            let cand = if inside { a } else { 1. - a } + d2.sqrt();
                                            if cand < best {
                                                best_bytes = p;
                                                best = half_round(cand.min(65504.));
                                                let lim = best.next_up();
                                                best_sq = lim * lim;
                                            }
                                        }
                                    }
                                    *out = best_bytes;
                                }
                            }
                        },
                    );
                } else {
                    write_mip_rows(&mut dst, max_x, max_y, 24, |x, y| {
                        let xi = x as i32;
                        let yi = y as i32;
                        let inside = flood_alpha(mask, xi, yi) > thresh;
                        let mut best = 1e30_f32;
                        let mut found = false;
                        let mut seed = [x as u32, y as u32];
                        for i in -1i32..=1 {
                            for j in -1i32..=1 {
                                let s = flood_seed(
                                    seeds,
                                    xi.wrapping_add(i.wrapping_mul(jump)),
                                    yi.wrapping_add(j.wrapping_mul(jump)),
                                );
                                if s[0] == 0 {
                                    continue;
                                }
                                let dx = xi as f32 - s[0] as f32;
                                let dy = yi as f32 - s[1] as f32;
                                let a = flood_alpha(mask, s[0] as i32, s[1] as i32);
                                let cand = if inside { a } else { 1. - a } + (dx * dx + dy * dy).sqrt();
                                if cand < best {
                                    seed = s;
                                    best = half_round(cand.min(65504.));
                                    found = true;
                                }
                            }
                        }
                        if !found {
                            seed = [0, 0];
                        }
                        flood_pack(seed)
                    });
                }
            }
            25 => {
                let p = resolve_uniform(&step.bindings[0])?;
                let mask = resolve_tex(&step.bindings[2], frame, textures, images)?;
                let seeds = resolve_tex(&step.bindings[3], frame, textures, images)?;
                prepare_clear(&mut dst, max_x, max_y);
                let mask_r8 = match mask {
                    TexRef::Texture(t) => match &t.mips[0].data {
                        MipData::R8(b) => Some((b.as_slice(), t.mips[0].width, t.mips[0].height)),
                        _ => None,
                    },
                    TexRef::Mip(m) => match &m.data {
                        MipData::R8(b) => Some((b.as_slice(), m.width, m.height)),
                        _ => None,
                    },
                    TexRef::Frame(_) => None,
                };
                let seeds_u8 = match seeds {
                    TexRef::Texture(t) => match &t.mips[0].data {
                        MipData::Rgba8(b) => Some((b.as_slice(), t.mips[0].width, t.mips[0].height)),
                        _ => None,
                    },
                    TexRef::Mip(m) => match &m.data {
                        MipData::Rgba8(b) => Some((b.as_slice(), m.width, m.height)),
                        _ => None,
                    },
                    TexRef::Frame(_) => None,
                };
                if let (Some((mb, mw, mh)), Some((sb, sw, sh)), MipData::R32F(df)) =
                    (mask_r8, seeds_u8, &mut dst.data)
                {
                    let table = r8_half();
                    let dw = dst.width;
                    let n_workers = lens_workers(max_x * max_y * 8, max_y);
                    let per = strip_rows(max_y, n_workers, 4);
                    let alpha_at = |x: i32, y: i32| -> f32 {
                        if x < 0 || y < 0 || x >= mw as i32 || y >= mh as i32 {
                            0.
                        } else {
                            table[usize::from(mb[y as usize * mw + x as usize])]
                        }
                    };
                    par_strips(
                        df[..max_y * dw].chunks_mut(per * dw).enumerate(),
                        n_workers,
                        |(ci, chunk)| {
                            let y0 = ci * per;
                            for (ly, row) in chunk.chunks_exact_mut(dw).enumerate() {
                                let y = y0 + ly;
                                let yi = y as i32;
                                for (x, out) in row[..max_x].iter_mut().enumerate() {
                                    let xi = x as i32;
                                    let (s0, s1) = if x < sw && y < sh {
                                        let off = (y * sw + x) * 4;
                                        (
                                            u32::from(sb[off]) + (u32::from(sb[off + 1]) << 8),
                                            u32::from(sb[off + 2]) + (u32::from(sb[off + 3]) << 8),
                                        )
                                    } else {
                                        (0, 0)
                                    };
                                    let inside = p[0] < alpha_at(xi, yi);
                                    let dx = xi as f32 - s0 as f32;
                                    let dy = yi as f32 - s1 as f32;
                                    let big_l = (dx * dx + dy * dy).sqrt();
                                    let d = (if inside { -big_l } else { big_l }
                                        + 0.5
                                        - alpha_at(s0 as i32, s1 as i32))
                                        * p[1];
                                    *out = half_round(d);
                                }
                            }
                        },
                    );
                } else {
                    write_mip_rows(&mut dst, max_x, max_y, 8, |x, y| {
                        let xi = x as i32;
                        let yi = y as i32;
                        let s = flood_seed(seeds, xi, yi);
                        let inside = p[0] < flood_alpha(mask, xi, yi);
                        let dx = xi as f32 - s[0] as f32;
                        let dy = yi as f32 - s[1] as f32;
                        let big_l = (dx * dx + dy * dy).sqrt();
                        let d = (if inside { -big_l } else { big_l }
                            + 0.5
                            - flood_alpha(mask, s[0] as i32, s[1] as i32))
                            * p[1];
                        [half_round(d), 0., 0., 1.]
                    });
                }
            }
            _ => return None,
        }
        Some(())
    })();
    put_compute_target(step.target, dst, textures, &mut image_out)?;
    result
}

fn draw_rect(area: Option<[f32; 4]>, dims: [usize; 2]) -> [i32; 4] {
    match area {
        Some([x, y, w, h]) => {
            let x0 = (x.floor() as i32).clamp(0, dims[0] as i32);
            let y0 = (y.floor() as i32).clamp(0, dims[1] as i32);
            let x1 = ((x + w).ceil() as i32).clamp(x0, dims[0] as i32);
            let y1 = ((y + h).ceil() as i32).clamp(y0, dims[1] as i32);
            [x0, y0, x1, y1]
        }
        None => [0, 0, dims[0] as i32, dims[1] as i32],
    }
}

fn tint_pixel(v: &[f32], b: [f32; 4], di: f32, fwi: f32) -> [f32; 4] {
    let bz = [v[29], v[30], v[31], v[32]];
    let g = if di <= v[22] {
        v[25]
    } else if di <= v[23] {
        mix(v[25], v[26], (di - v[22]) / (v[23] - v[22]).max(1e-6))
    } else if di <= v[24] {
        mix(
            v[26],
            v[27],
            bezier_y((di - v[23]) / (v[24] - v[23]).max(1e-6), bz),
        )
    } else {
        v[27]
    };
    let cov = g * saturate(0.5 - (di + v[28]) / fwi);
    if cov <= 0. {
        b
    } else {
        vibrant(v, cov, b, v[20], v[33] > 0.)
    }
}

fn rim_pixel_fast(
    is_linear: bool,
    (to_lin, to_enc): (&FastPow, &FastPow),
    v: &[f32],
    b0: [f32; 4],
    s: [f32; 4],
    dd: f32,
    fwi: f32,
) -> [f32; 4] {
    let il = 1. / (s[1] * s[1] + s[2] * s[2]).max(1e-12).sqrt();
    let dk = v[25] * (il * s[1]) + v[26] * (il * s[2]);
    let i1 = band(dd, fwi, v[22], v[32], v[23], dk);
    let i2 = band(dd, fwi, v[27], v[32], v[28], -dk);
    let i3 = band(dd, fwi, v[34], 1., v[35], dk);
    let i4 = band(dd, fwi, v[37], 1., v[38], -dk);
    if ((i2 + i1) + i3) + i4 < 1e-6 || dd < -5. {
        b0
    } else {
        let b = lin4p_with(is_linear, to_lin, b0);
        let a = (gain(i3, v[36]) + gain(i1, v[24])) * v[45]
            + (gain(i4, v[39]) + gain(i2, v[29])) * v[49];
        enc4p_with(is_linear, to_enc, vibrant(v, a * v[50], b, v[20], false))
    }
}

fn mip_blend_store(dst: &mut Mip, x: usize, y: usize, s: [f32; 4], blend: Blend) {
    let out = match blend {
        Blend::Replace => s,
        Blend::SourceOver => {
            let clamp_src = matches!(dst.data, MipData::Rgba8(_));
            over4(
                dst.get_unchecked(x, y),
                if clamp_src { s.map(|v| v.clamp(0., 1.)) } else { s },
            )
        }
    };
    dst.store(x, y, out);
}

#[inline(always)]
fn store_rgba8_blend(px: &mut [u8; 4], s: [f32; 4], blend: Blend) {
    let out = match blend {
        Blend::Replace => s,
        Blend::SourceOver => {
            let cur = [
                U8_NORM[usize::from(px[0])],
                U8_NORM[usize::from(px[1])],
                U8_NORM[usize::from(px[2])],
                U8_NORM[usize::from(px[3])],
            ];
            over4(cur, s.map(|v| v.clamp(0., 1.)))
        }
    };
    *px = [to_u8(out[0]), to_u8(out[1]), to_u8(out[2]), to_u8(out[3])];
}

#[inline(always)]
fn store_rgba16f_blend(px: &mut [f32; 4], s: [f32; 4], blend: Blend) {
    let out = match blend {
        Blend::Replace => s,
        Blend::SourceOver => over4(*px, s),
    };
    *px = [
        half_round(out[0]),
        half_round(out[1]),
        half_round(out[2]),
        half_round(out[3]),
    ];
}

fn draw_rows_to_frame(
    frame: &mut FrameBuf,
    rect: [i32; 4],
    blend: Blend,
    effort: usize,
    eval: impl Fn(i32, i32, [u8; 4]) -> [f32; 4] + Sync,
) {
    let fx0 = rect[0].max(frame.origin[0]);
    let fy0 = rect[1].max(frame.origin[1]);
    let fx1 = rect[2].min(frame.origin[0] + frame.width as i32);
    let fy1 = rect[3].min(frame.origin[1] + frame.height as i32);
    if fx1 <= fx0 || fy1 <= fy0 {
        return;
    }
    let rw = (fx1 - fx0) as usize;
    let rh = (fy1 - fy0) as usize;
    let ox = frame.origin[0];
    let oy = frame.origin[1];
    let fw = frame.width;
    let lx0 = (fx0 - ox) as usize;
    let ly0 = (fy0 - oy) as usize;
    let n_workers = lens_workers(rw * rh * effort, rh);
    let per = strip_rows(rh, n_workers, 4);
    let slice = &mut frame.bgra[ly0 * fw * 4..(ly0 + rh) * fw * 4];
    par_strips(
        slice.chunks_mut(per * fw * 4).enumerate(),
        n_workers,
        |(ci, chunk)| {
            let y_base = fy0 + (ci * per) as i32;
            for (ly, row) in chunk.chunks_exact_mut(fw * 4).enumerate() {
                let py = y_base + ly as i32;
                let pixels = row[lx0 * 4..(lx0 + rw) * 4].as_chunks_mut::<4>().0;
                for (dx, px_slot) in pixels.iter_mut().enumerate() {
                    let v = eval(fx0 + dx as i32, py, *px_slot);
                    *px_slot = blend_bgra(*px_slot, v, blend);
                }
            }
        },
    );
}

fn draw_quads_to_frame(
    frame: &mut FrameBuf,
    rect: [i32; 4],
    blend: Blend,
    effort: usize,
    eval_quad: impl Fn(i32, i32, [[u8; 4]; 4]) -> [[f32; 4]; 4] + Sync,
) {
    let fx0 = rect[0].max(frame.origin[0]);
    let fy0 = rect[1].max(frame.origin[1]);
    let fx1 = rect[2].min(frame.origin[0] + frame.width as i32);
    let fy1 = rect[3].min(frame.origin[1] + frame.height as i32);
    if fx1 <= fx0 || fy1 <= fy0 {
        return;
    }
    let ox = frame.origin[0];
    let oy = frame.origin[1];
    let fw = frame.width;
    let qx0 = fx0 & !1;
    let mut y_cur = fy0;
    if (y_cur & 1) != 0 {
        let qy = y_cur - 1;
        let ly = (y_cur - oy) as usize;
        let row = frame.bgra[ly * fw * 4..(ly + 1) * fw * 4].as_chunks_mut::<4>().0;
        let mut qx = qx0;
        while qx < fx1 {
            let mut old = [[0u8; 4]; 4];
            if qx >= fx0 {
                old[2] = row[(qx - ox) as usize];
            }
            if qx + 1 >= fx0 && qx + 1 < fx1 {
                old[3] = row[(qx + 1 - ox) as usize];
            }
            let out = eval_quad(qx, qy, old);
            if qx >= fx0 {
                let i = (qx - ox) as usize;
                row[i] = blend_bgra(row[i], out[2], blend);
            }
            if qx + 1 >= fx0 && qx + 1 < fx1 {
                let i = (qx + 1 - ox) as usize;
                row[i] = blend_bgra(row[i], out[3], blend);
            }
            qx += 2;
        }
        y_cur += 1;
    }
    if y_cur >= fy1 {
        return;
    }
    let rem_h = (fy1 - y_cur) as usize;
    let q_rows = rem_h.div_ceil(2);
    let rw = (fx1 - fx0) as usize;
    let n_workers = lens_workers(rw * rem_h * effort, q_rows);
    let q_per = strip_rows(q_rows, n_workers, 2);
    let ly0 = (y_cur - oy) as usize;
    let slice = &mut frame.bgra[ly0 * fw * 4..(ly0 + rem_h) * fw * 4];
    par_strips(
        slice.chunks_mut(q_per * 2 * fw * 4).enumerate(),
        n_workers,
        |(ci, chunk)| {
            let y_base = y_cur + (ci * q_per * 2) as i32;
            for (pair_idx, pair) in chunk.chunks_mut(2 * fw * 4).enumerate() {
                let qy = y_base + (pair_idx * 2) as i32;
                let has_bot = pair.len() > fw * 4;
                let (top_raw, bot_raw) = if has_bot {
                    pair.split_at_mut(fw * 4)
                } else {
                    (pair, &mut [][..])
                };
                let top_row = top_raw.as_chunks_mut::<4>().0;
                let bot_row = bot_raw.as_chunks_mut::<4>().0;
                let mut qx = qx0;
                while qx < fx1 {
                    let in0 = qx >= fx0;
                    let in1 = qx + 1 >= fx0 && qx + 1 < fx1;
                    let mut old = [[0u8; 4]; 4];
                    if in0 {
                        old[0] = top_row[(qx - ox) as usize];
                        if has_bot {
                            old[2] = bot_row[(qx - ox) as usize];
                        }
                    }
                    if in1 {
                        old[1] = top_row[(qx + 1 - ox) as usize];
                        if has_bot {
                            old[3] = bot_row[(qx + 1 - ox) as usize];
                        }
                    }
                    let out = eval_quad(qx, qy, old);
                    if in0 {
                        let i = (qx - ox) as usize;
                        top_row[i] = blend_bgra(old[0], out[0], blend);
                        if has_bot {
                            bot_row[i] = blend_bgra(old[2], out[2], blend);
                        }
                    }
                    if in1 {
                        let i = (qx + 1 - ox) as usize;
                        top_row[i] = blend_bgra(old[1], out[1], blend);
                        if has_bot {
                            bot_row[i] = blend_bgra(old[3], out[3], blend);
                        }
                    }
                    qx += 2;
                }
            }
        },
    );
}

fn draw_rows_to_mip(
    dst: &mut Mip,
    rect: [i32; 4],
    blend: Blend,
    effort: usize,
    eval: impl Fn(i32, i32) -> [f32; 4] + Sync,
) {
    let [x0, y0, x1, y1] = rect;
    let rw = (x1 - x0) as usize;
    let rh = (y1 - y0) as usize;
    if rw == 0 || rh == 0 {
        return;
    }
    let w = dst.width;
    let n_workers = lens_workers(rw * rh * effort, rh);
    let per = strip_rows(rh, n_workers, 4);
    match &mut dst.data {
        MipData::Rgba8(b) => {
            let slice = &mut b[y0 as usize * w * 4..y1 as usize * w * 4];
            par_strips(
                slice.chunks_mut(per * w * 4).enumerate(),
                n_workers,
                |(ci, chunk)| {
                    let yb = y0 + (ci * per) as i32;
                    for (ly, row) in chunk.chunks_exact_mut(w * 4).enumerate() {
                        let py = yb + ly as i32;
                        let pixels = row[x0 as usize * 4..x1 as usize * 4].as_chunks_mut::<4>().0;
                        for (dx, slot) in pixels.iter_mut().enumerate() {
                            store_rgba8_blend(slot, eval(x0 + dx as i32, py), blend);
                        }
                    }
                },
            );
        }
        MipData::Rgba16F(f) => {
            let slice = &mut f[y0 as usize * w * 4..y1 as usize * w * 4];
            par_strips(
                slice.chunks_mut(per * w * 4).enumerate(),
                n_workers,
                |(ci, chunk)| {
                    let yb = y0 + (ci * per) as i32;
                    for (ly, row) in chunk.chunks_exact_mut(w * 4).enumerate() {
                        let py = yb + ly as i32;
                        let pixels = row[x0 as usize * 4..x1 as usize * 4].as_chunks_mut::<4>().0;
                        for (dx, slot) in pixels.iter_mut().enumerate() {
                            store_rgba16f_blend(slot, eval(x0 + dx as i32, py), blend);
                        }
                    }
                },
            );
        }
        _ => {
            for py in y0..y1 {
                for px in x0..x1 {
                    mip_blend_store(dst, px as usize, py as usize, eval(px, py), blend);
                }
            }
        }
    }
}

fn draw_quads_to_mip(
    dst: &mut Mip,
    rect: [i32; 4],
    blend: Blend,
    effort: usize,
    eval_quad: impl Fn(i32, i32) -> [[f32; 4]; 4] + Sync,
) {
    let [x0, y0, x1, y1] = rect;
    let rw = (x1 - x0) as usize;
    let rh = (y1 - y0) as usize;
    if rw == 0 || rh == 0 {
        return;
    }
    let w = dst.width;
    let qx0 = x0 & !1;
    let mut y_cur = y0;
    if (y_cur & 1) != 0 {
        let qy = y_cur - 1;
        let mut qx = qx0;
        while qx < x1 {
            let out = eval_quad(qx, qy);
            if qx >= x0 {
                mip_blend_store(dst, qx as usize, y_cur as usize, out[2], blend);
            }
            if qx + 1 >= x0 && qx + 1 < x1 {
                mip_blend_store(dst, (qx + 1) as usize, y_cur as usize, out[3], blend);
            }
            qx += 2;
        }
        y_cur += 1;
    }
    if y_cur >= y1 {
        return;
    }
    let rem_h = (y1 - y_cur) as usize;
    let q_rows = rem_h.div_ceil(2);
    let n_workers = lens_workers(rw * rem_h * effort, q_rows);
    let q_per = strip_rows(q_rows, n_workers, 2);
    match &mut dst.data {
        MipData::Rgba8(b) => {
            let slice = &mut b[y_cur as usize * w * 4..y1 as usize * w * 4];
            par_strips(
                slice.chunks_mut(q_per * 2 * w * 4).enumerate(),
                n_workers,
                |(ci, chunk)| {
                    let yb = y_cur + (ci * q_per * 2) as i32;
                    for (pi, pair) in chunk.chunks_mut(2 * w * 4).enumerate() {
                        let qy = yb + (pi * 2) as i32;
                        let has_bot = pair.len() > w * 4;
                        let (top_raw, bot_raw) = if has_bot {
                            pair.split_at_mut(w * 4)
                        } else {
                            (pair, &mut [][..])
                        };
                        let top = top_raw.as_chunks_mut::<4>().0;
                        let bot = bot_raw.as_chunks_mut::<4>().0;
                        let mut qx = qx0;
                        while qx < x1 {
                            let out = eval_quad(qx, qy);
                            if qx >= x0 {
                                store_rgba8_blend(&mut top[qx as usize], out[0], blend);
                                if has_bot {
                                    store_rgba8_blend(&mut bot[qx as usize], out[2], blend);
                                }
                            }
                            if qx + 1 >= x0 && qx + 1 < x1 {
                                store_rgba8_blend(&mut top[(qx + 1) as usize], out[1], blend);
                                if has_bot {
                                    store_rgba8_blend(&mut bot[(qx + 1) as usize], out[3], blend);
                                }
                            }
                            qx += 2;
                        }
                    }
                },
            );
        }
        MipData::Rgba16F(f) => {
            let slice = &mut f[y_cur as usize * w * 4..y1 as usize * w * 4];
            par_strips(
                slice.chunks_mut(q_per * 2 * w * 4).enumerate(),
                n_workers,
                |(ci, chunk)| {
                    let yb = y_cur + (ci * q_per * 2) as i32;
                    for (pi, pair) in chunk.chunks_mut(2 * w * 4).enumerate() {
                        let qy = yb + (pi * 2) as i32;
                        let has_bot = pair.len() > w * 4;
                        let (top_raw, bot_raw) = if has_bot {
                            pair.split_at_mut(w * 4)
                        } else {
                            (pair, &mut [][..])
                        };
                        let top = top_raw.as_chunks_mut::<4>().0;
                        let bot = bot_raw.as_chunks_mut::<4>().0;
                        let mut qx = qx0;
                        while qx < x1 {
                            let out = eval_quad(qx, qy);
                            if qx >= x0 {
                                store_rgba16f_blend(&mut top[qx as usize], out[0], blend);
                                if has_bot {
                                    store_rgba16f_blend(&mut bot[qx as usize], out[2], blend);
                                }
                            }
                            if qx + 1 >= x0 && qx + 1 < x1 {
                                store_rgba16f_blend(&mut top[(qx + 1) as usize], out[1], blend);
                                if has_bot {
                                    store_rgba16f_blend(&mut bot[(qx + 1) as usize], out[3], blend);
                                }
                            }
                            qx += 2;
                        }
                    }
                },
            );
        }
        _ => {
            let mut qy = y_cur;
            while qy < y1 {
                let mut qx = qx0;
                while qx < x1 {
                    let out = eval_quad(qx, qy);
                    for (idx, (dx, dy)) in [(0, 0), (1, 0), (0, 1), (1, 1)].into_iter().enumerate() {
                        let (px, py) = (qx + dx, qy + dy);
                        if px >= x0 && px < x1 && py >= y_cur && py < y1 {
                            mip_blend_store(dst, px as usize, py as usize, out[idx], blend);
                        }
                    }
                    qx += 2;
                }
                qy += 2;
            }
        }
    }
}

fn draw_rows_staged_frame(
    frame: &mut FrameBuf,
    rect: [i32; 4],
    blend: Blend,
    effort: usize,
    eval: impl Fn(&FrameBuf, i32, i32) -> [f32; 4] + Sync,
) {
    let fx0 = rect[0].max(frame.origin[0]);
    let fy0 = rect[1].max(frame.origin[1]);
    let fx1 = rect[2].min(frame.origin[0] + frame.width as i32);
    let fy1 = rect[3].min(frame.origin[1] + frame.height as i32);
    if fx1 <= fx0 || fy1 <= fy0 {
        return;
    }
    let rw = (fx1 - fx0) as usize;
    let rh = (fy1 - fy0) as usize;
    let ox = frame.origin[0];
    let oy = frame.origin[1];
    let fw = frame.width;
    let lx0 = (fx0 - ox) as usize;
    let ly0 = (fy0 - oy) as usize;
    let mut out_buf = vec![[0u8; 4]; rw * rh];
    let n_workers = lens_workers(rw * rh * effort, rh);
    let per = strip_rows(rh, n_workers, 4);
    {
        let fref: &FrameBuf = frame;
        par_strips(
            out_buf.chunks_mut(per * rw).enumerate(),
            n_workers,
            |(ci, chunk)| {
                let yb = fy0 + (ci * per) as i32;
                for (ly, row) in chunk.chunks_exact_mut(rw).enumerate() {
                    let py = yb + ly as i32;
                    let src_row_off = (py - oy) as usize * fw + lx0;
                    for (dx, slot) in row.iter_mut().enumerate() {
                        let off = (src_row_off + dx) * 4;
                        let old = [
                            fref.bgra[off],
                            fref.bgra[off + 1],
                            fref.bgra[off + 2],
                            fref.bgra[off + 3],
                        ];
                        let v = eval(fref, fx0 + dx as i32, py);
                        *slot = blend_bgra(old, v, blend);
                    }
                }
            },
        );
    }
    for ly in 0..rh {
        let dst_off = ((ly0 + ly) * fw + lx0) * 4;
        frame.bgra[dst_off..dst_off + rw * 4]
            .copy_from_slice(out_buf[ly * rw..(ly + 1) * rw].as_flattened());
    }
}

fn draw_quads_staged_frame(
    frame: &mut FrameBuf,
    rect: [i32; 4],
    blend: Blend,
    effort: usize,
    eval_quad: impl Fn(&FrameBuf, i32, i32) -> [[f32; 4]; 4] + Sync,
) {
    let fx0 = rect[0].max(frame.origin[0]);
    let fy0 = rect[1].max(frame.origin[1]);
    let fx1 = rect[2].min(frame.origin[0] + frame.width as i32);
    let fy1 = rect[3].min(frame.origin[1] + frame.height as i32);
    if fx1 <= fx0 || fy1 <= fy0 {
        return;
    }
    let rw = (fx1 - fx0) as usize;
    let rh = (fy1 - fy0) as usize;
    let ox = frame.origin[0];
    let oy = frame.origin[1];
    let fw = frame.width;
    let lx0 = (fx0 - ox) as usize;
    let ly0 = (fy0 - oy) as usize;
    let mut out_buf = vec![[0u8; 4]; rw * rh];
    let qx0 = fx0 & !1;
    let qy0 = fy0 & !1;
    let q_rows = ((fy1 - qy0) as usize).div_ceil(2);
    let n_workers = lens_workers(rw * rh * effort, q_rows);
    let mut y_cur = fy0;
    if (y_cur & 1) != 0 {
        let qy = y_cur - 1;
        let row = &mut out_buf[..rw];
        let src_row_off = (y_cur - oy) as usize * fw + lx0;
        let mut qx = qx0;
        while qx < fx1 {
            let out = eval_quad(frame, qx, qy);
            if qx >= fx0 {
                let dx = (qx - fx0) as usize;
                let off = (src_row_off + dx) * 4;
                let old = [frame.bgra[off], frame.bgra[off + 1], frame.bgra[off + 2], frame.bgra[off + 3]];
                row[dx] = blend_bgra(old, out[2], blend);
            }
            if qx + 1 >= fx0 && qx + 1 < fx1 {
                let dx = (qx + 1 - fx0) as usize;
                let off = (src_row_off + dx) * 4;
                let old = [frame.bgra[off], frame.bgra[off + 1], frame.bgra[off + 2], frame.bgra[off + 3]];
                row[dx] = blend_bgra(old, out[3], blend);
            }
            qx += 2;
        }
        y_cur += 1;
    }
    if y_cur < fy1 {
        let start_row = (y_cur - fy0) as usize;
        let rem_h = (fy1 - y_cur) as usize;
        let rem_q = rem_h.div_ceil(2);
        let q_per = strip_rows(rem_q, n_workers, 2);
        let fref: &FrameBuf = frame;
        par_strips(
            out_buf[start_row * rw..].chunks_mut(q_per * 2 * rw).enumerate(),
            n_workers,
            |(ci, chunk)| {
                let yb = y_cur + (ci * q_per * 2) as i32;
                for (pi, pair) in chunk.chunks_mut(2 * rw).enumerate() {
                    let qy = yb + (pi * 2) as i32;
                    let has_bot = pair.len() > rw;
                    let (top_row, bot_row) = if has_bot {
                        pair.split_at_mut(rw)
                    } else {
                        (pair, &mut [][..])
                    };
                    let top_src = (qy - oy) as usize * fw + lx0;
                    let bot_src = if has_bot { (qy + 1 - oy) as usize * fw + lx0 } else { 0 };
                    let mut qx = qx0;
                    while qx < fx1 {
                        let out = eval_quad(fref, qx, qy);
                        if qx >= fx0 {
                            let dx = (qx - fx0) as usize;
                            let off = (top_src + dx) * 4;
                            let old = [fref.bgra[off], fref.bgra[off + 1], fref.bgra[off + 2], fref.bgra[off + 3]];
                            top_row[dx] = blend_bgra(old, out[0], blend);
                            if has_bot {
                                let off = (bot_src + dx) * 4;
                                let old = [fref.bgra[off], fref.bgra[off + 1], fref.bgra[off + 2], fref.bgra[off + 3]];
                                bot_row[dx] = blend_bgra(old, out[2], blend);
                            }
                        }
                        if qx + 1 >= fx0 && qx + 1 < fx1 {
                            let dx = (qx + 1 - fx0) as usize;
                            let off = (top_src + dx) * 4;
                            let old = [fref.bgra[off], fref.bgra[off + 1], fref.bgra[off + 2], fref.bgra[off + 3]];
                            top_row[dx] = blend_bgra(old, out[1], blend);
                            if has_bot {
                                let off = (bot_src + dx) * 4;
                                let old = [fref.bgra[off], fref.bgra[off + 1], fref.bgra[off + 2], fref.bgra[off + 3]];
                                bot_row[dx] = blend_bgra(old, out[3], blend);
                            }
                        }
                        qx += 2;
                    }
                }
            },
        );
    }
    for ly in 0..rh {
        let dst_off = ((ly0 + ly) * fw + lx0) * 4;
        frame.bgra[dst_off..dst_off + rw * 4]
            .copy_from_slice(out_buf[ly * rw..(ly + 1) * rw].as_flattened());
    }
}

struct ControlCtx<'a> {
    p: &'a [f32],
    is_linear: bool,
    to_lin: &'static FastPow,
    to_enc: &'static FastPow,
    off: bool,
    has_stretch: bool,
    has_aux: bool,
    has_clip: bool,
    has_hole: bool,
    has_shadow: bool,
    has_dither: bool,
    clear_on_zero: bool,
    aux_nonneg: bool,
}

impl<'a> ControlCtx<'a> {
    fn new(u: &[f32], p: &'a [f32], aux: TexRef<'_>) -> Self {
        let (to_lin, to_enc) = srgb_powers();
        let aux_nonneg = match aux {
            TexRef::Frame(_) => true,
            TexRef::Texture(t) => matches!(t.mips[0].data, MipData::Rgba8(_) | MipData::R8(_)),
            TexRef::Mip(m) => matches!(m.data, MipData::Rgba8(_) | MipData::R8(_)),
        };
        Self {
            p,
            is_linear: linear_light(u),
            to_lin,
            to_enc,
            off: p[69] > 0.5,
            has_stretch: p[29] > 0.5,
            has_aux: p[36] > 0.5,
            has_clip: p[45] > 0.5,
            has_hole: p[53] > 0.5,
            has_shadow: p[56] > 0.5,
            has_dither: p[63] > 0.5,
            clear_on_zero: p[47] > 1.5,
            aux_nonneg,
        }
    }

    #[inline(always)]
    fn eval(&self, px: i32, py: i32, dst_raw: [f32; 4], aux: TexRef<'_>, noise: TexRef<'_>) -> [f32; 4] {
        let p = self.p;
        let fpx = px as f32 + 0.5 + p[80];
        let fpy = py as f32 + 0.5 + p[81];
        let root = [fpx + p[76], fpy + p[77]];
        let pt = [root[0] / p[22], root[1] / p[22]];
        let clipped = if self.has_clip {
            let c = stretched_coverage(p, pt, [p[40], p[41], p[42], p[43]], p[44]);
            if c <= 0. {
                return if self.clear_on_zero {
                    [0.; 4]
                } else if self.is_linear {
                    enc4p_with(true, self.to_enc, lin4p_with(true, self.to_lin, dst_raw))
                } else {
                    dst_raw
                };
            }
            c
        } else {
            1.0f32
        };
        let mut cov = p[21];
        if self.has_stretch && (!self.aux_nonneg || cov > 0.) {
            cov *= stretched_coverage(p, pt, [p[24], p[25], p[26], p[27]], p[28]);
        }
        if self.has_aux && (cov != 0. || !self.aux_nonneg) {
            cov *= aux.sample_level([(pt[0] - p[32]) / p[34], (pt[1] - p[33]) / p[35]], 0.)[0];
        }
        if !self.off {
            cov *= clipped;
        }
        if cov <= 0. {
            return if self.clear_on_zero {
                [0.; 4]
            } else if self.is_linear {
                enc4p_with(true, self.to_enc, lin4p_with(true, self.to_lin, dst_raw))
            } else {
                dst_raw
            };
        }
        if self.has_hole {
            cov *= 1. - squircle_coverage(pt, [p[48], p[49], p[50], p[51]], p[52], p[22]);
            if cov <= 0. {
                return if self.clear_on_zero {
                    [0.; 4]
                } else if self.is_linear {
                    enc4p_with(true, self.to_enc, lin4p_with(true, self.to_lin, dst_raw))
                } else {
                    dst_raw
                };
            }
        }
        if self.has_shadow {
            let centre = [p[57], p[58]];
            if p[70] > 0. {
                cov *= sampled_shadow(p, aux, pt, centre, p[59], p[70]);
            } else {
                let mut sh = p[61] * control_box_shadow(pt, centre, p[59], p[60]);
                if self.off {
                    sh = (sh * 255.).round() / 255.;
                }
                cov *= sh;
            }
            if cov <= 0. {
                return if self.clear_on_zero {
                    [0.; 4]
                } else if self.is_linear {
                    enc4p_with(true, self.to_enc, lin4p_with(true, self.to_lin, dst_raw))
                } else {
                    dst_raw
                };
            }
        }
        let dst = lin4p_with(self.is_linear, self.to_lin, dst_raw);
        let mut dither = false;
        let mut amount = 0.0f32;
        if self.has_dither {
            let rpx = root[0].floor();
            let up = p[68] - 1. - root[1].floor();
            if rpx >= p[64] && rpx < p[66] && up >= p[65] && up < p[67] {
                let ax = ((rpx - p[64]) as u32 & 31) as i32;
                let ay = ((up - p[65]) as u32 & 31) as i32;
                amount = (noise.load(ax, ay)[0] * 255.).round() / 255. - 0.5;
                dither = true;
            }
        }
        let res = if self.off {
            let mut a = cov;
            if dither && a > 0. && a < 1. {
                a = saturate(a + amount * p[71]);
            }
            let source = vibrant_source(p, a, dst, p[20]);
            if p[69] > 1.5 {
                mix4(dst, over4(dst, source), clipped)
            } else {
                let c = scale4(quantize4(source), clipped);
                if self.clear_on_zero { c } else { over4(dst, c) }
            }
        } else {
            let source = vibrant_source(p, cov, dst, p[20]);
            let c = if p[62] > 0.5 { quantize4(source) } else { source };
            over4(dst, c)
        };
        enc4p_with(self.is_linear, self.to_enc, res)
    }
}

fn eval_entry8_quad(
    [qx, qy]: [i32; 2],
    eval_pt: impl Fn(i32, i32) -> [f32; 2],
    sdf_ctx: &SdfCtx,
    [sdf, tex, aux]: [TexRef<'_>; 3],
    p: &[f32],
    ds: [f32; 2],
) -> [[f32; 4]; 4] {
    let tdims = tex.dims();
    let adims = aux.dims();
    let pts = [
        eval_pt(qx, qy),
        eval_pt(qx + 1, qy),
        eval_pt(qx, qy + 1),
        eval_pt(qx + 1, qy + 1),
    ];
    let ss = pts.map(|pt| sdf_ctx.eval(sdf, pt, false));
    let e = ss.map(|s| -s[0]);
    let fw = quad_fwidth(e, 0.0001);
    let mut out = [[0.0f32; 4]; 4];
    for (idx, (dx, dy)) in [(0, 0), (1, 0), (0, 1), (1, 1)].into_iter().enumerate() {
        let (px, py) = (qx + dx, qy + dy);
        let fpx = px as f32 + 0.5 + p[80];
        let fpy = py as f32 + 0.5 + p[81];
        let whole = [fpx + p[76], fpy + p[77]];
        let dst = scale4(tex.load(fpx as i32, fpy as i32), 1. - p[8]);
        out[idx] = if !(whole[0] >= p[0]
            && whole[0] < p[2]
            && whole[1] >= p[1]
            && whole[1] < p[3])
        {
            dst
        } else {
            let s = ss[idx];
            let ei = e[idx];
            let fwi = fw[idx];
            let cov = if ei < -5. {
                0.
            } else {
                saturate(ei / fwi + 0.5) * s[3]
            };
            if cov < 0.003921569 {
                dst
            } else {
                let height = p[4];
                let h = saturate(ei / height);
                let m = (1. - (1. - h) * (1. - h)).sqrt();
                let gate = saturate((height - ei) / fwi + 0.5);
                let vx = (1. - m) * s[1] * gate * ds[0];
                let vy = (1. - m) * s[2] * gate * ds[1];
                let mut bend = [p[5] * vx, p[5] * vy];
                let ax = (fpx - p[78]) as i32;
                let ay = (fpy - p[79]) as i32;
                let aux_a = if ax >= 0
                    && ay >= 0
                    && ax < adims[0] as i32
                    && ay < adims[1] as i32
                {
                    aux.load(ax, ay)[3]
                } else {
                    0.
                };
                let mut k = aux_a.max(p[7].max(p[8]));
                if p[7] > 0. {
                    let lo_x = (p[0] - 0.001).ceil() + 0.5;
                    let lo_y = (p[1] - 0.001).ceil() + 0.5;
                    let hi_x = (p[2] + 0.001).floor() - 0.5;
                    let hi_y = (p[3] + 0.001).floor() - 0.5;
                    bend = [
                        (whole[0] + bend[0]).max(lo_x).min(hi_x) - whole[0],
                        (whole[1] + bend[1]).max(lo_y).min(hi_y) - whole[1],
                    ];
                    let min_side = ((p[2] - p[0]) / ds[0]).min((p[3] - p[1]) / ds[1]);
                    let corner = [0.5 * min_side * ds[0], 0.5 * min_side * ds[1]];
                    if (whole[0] < p[0] + corner[0] || whole[0] >= p[2] - corner[0])
                        && (whole[1] < p[1] + corner[1] || whole[1] >= p[3] - corner[1])
                    {
                        k = cov;
                    }
                }
                let sampled = tex.sample_level(
                    [
                        (fpx + bend[0]) / tdims[0] as f32,
                        (fpy + bend[1]) / tdims[1] as f32,
                    ],
                    0.,
                );
                let c = quantize4(scale4(sampled, cov));
                let inv = 1. - k * c[3];
                [
                    dst[0] * inv + k * c[0],
                    dst[1] * inv + k * c[1],
                    dst[2] * inv + k * c[2],
                    dst[3] * inv + k * c[3],
                ]
            }
        };
    }
    out
}

struct Foreground<'a> {
    u: &'a [f32],
    v: &'a [f32],
    ds: [f32; 2],
    refraction: [[f32; 2]; 2],
    aberration: [[f32; 2]; 2],
    rect: [f32; 4],
}

fn eval_entry9_quad(
    [qx, qy]: [i32; 2],
    eval_pt: impl Fn(i32, i32) -> [f32; 2],
    sdf_ctx: &SdfCtx,
    sdf: TexRef<'_>,
    tex: TexRef<'_>,
    foreground: &Foreground<'_>,
) -> [[f32; 4]; 4] {
    let Foreground { u, v, ds, refraction: [r1r, r2r], aberration: [r1a, r2a], rect } = *foreground;
    let content = rect[2] > 0.;
    let size = tex.dims().map(|n| n as f32);
    let pts = [
        eval_pt(qx, qy),
        eval_pt(qx + 1, qy),
        eval_pt(qx, qy + 1),
        eval_pt(qx + 1, qy + 1),
    ];
    let ss = pts.map(|pt| sdf_ctx.eval(sdf, pt, false));
    let d = ss.map(|s| s[0]);
    let fw = quad_fwidth(d, 0.0001);
    let mut out = [[0.0f32; 4]; 4];
    for idx in 0..4 {
        let s = ss[idx];
        out[idx] = if s[3] < 0.001 {
            [0.; 4]
        } else {
            let di = d[idx];
            let n = [s[1], s[2]];
            let cov = saturate(0.5 - di / fw[idx]);
            let vr = [dot2(r1r, n) * ds[0], dot2(r2r, n) * ds[1]];
            let va = [dot2(r2a, n) * ds[1], dot2(r1a, n) * ds[0]];
            let (uv, pixels, corner) = if content {
                (
                    [(pts[idx][0] - rect[0]) / rect[2], (pts[idx][1] - rect[1]) / rect[3]],
                    size,
                    [0., 0.],
                )
            } else {
                (
                    [pts[idx][0] / u[ul::CANVAS_SIZE], pts[idx][1] / u[ul::CANVAS_SIZE + 1]],
                    [
                        u[ul::CANVAS_SIZE] * u[ul::DEVICE_SCALE],
                        u[ul::CANVAS_SIZE + 1] * u[ul::DEVICE_SCALE],
                    ],
                    [v[22], v[23]],
                )
            };
            let b_r = bevel(v[4], v[5], -di - v[6]);
            let b_a = bevel(v[7], v[8], -di - v[9]);
            let base = [uv[0] + b_r * vr[0], uv[1] + b_r * vr[1]];
            let o = [b_a * va[0], b_a * va[1]];
            let mut acc = [0.0f32; 3];
            let mut sum = 0.0f32;
            for k in 0..3 {
                let w = 1. - k as f32 * 0.33333334;
                let c = tex.sample_level(
                    [
                        ((base[0] + w * o[0]) * pixels[0] - corner[0]) / size[0],
                        ((base[1] + w * o[1]) * pixels[1] - corner[1]) / size[1],
                    ],
                    0.,
                );
                let ia = 1. / c[3].max(1e-6);
                acc[0] += c[0] * ia * w;
                acc[1] += c[1] * ia * (1. - w);
                sum += c[3];
            }
            for k in 0..4 {
                let w = k as f32 * 0.33333334;
                let c = tex.sample_level(
                    [
                        ((base[0] - w * o[0]) * pixels[0] - corner[0]) / size[0],
                        ((base[1] - w * o[1]) * pixels[1] - corner[1]) / size[1],
                    ],
                    0.,
                );
                let ia = 1. / c[3].max(1e-6);
                acc[1] += c[1] * ia * (1. - w);
                acc[2] += c[2] * ia * w;
                sum += c[3];
            }
            let a = ((s[3] * 0.14285715) * cov) * sum;
            let rgb = [acc[0] * 0.5, acc[1] * 0.33333334, acc[2] * 0.5];
            let edr = u[ul::EDR_SCALE];
            let res = [rgb[0] * a * edr, rgb[1] * a * edr, rgb[2] * a * edr, a];
            let (es, ee) = (v[12], v[13]);
            let t = if ee != es {
                saturate((di - es) / (ee - es))
            } else if di > es {
                1.
            } else {
                0.
            };
            scale4(res, 1. - mix(v[14], v[15], t))
        };
    }
    out
}

fn reads_frame_beyond_clip(step: &Step) -> bool {
    if !step.bindings.iter().any(|b| matches!(b, Binding::Frame)) {
        return false;
    }
    if step.target != Target::Frame {
        return true;
    }
    match step.entry {
        2 | 3 => step.bindings.iter().skip(1).any(|b| matches!(b, Binding::Frame)),
        4..=7 => {
            step.bindings.iter().skip(1).any(|b| matches!(b, Binding::Frame))
                || resolve_uniform(&step.bindings[6]).is_none_or(|p| p[80] != 0. || p[81] != 0.)
        }
        21 => resolve_uniform(&step.bindings[2])
            .is_none_or(|p| p[0] as i32 != 0 || p[1] as i32 != 0),
        _ => true,
    }
}

fn run_draw(
    step: &Step,
    frame: &mut FrameBuf,
    textures: &mut [TextureBuf],
    images: &[TextureBuf],
    frame_clip: Option<[i32; 4]>,
    pool: &mut Vec<Mip>,
) -> Option<()> {
    let StepKind::Draw { blend, area } = step.kind else {
        return None;
    };
    ensure_step_inputs(step, textures, pool);
    let target_dims = match step.target {
        Target::Frame => frame.full,
        Target::Texture(i, mip) => {
            let m = textures.get(i)?.mips.get(mip as usize)?;
            [m.width, m.height]
        }
        Target::Image => return None,
    };
    let mut rect = draw_rect(area, target_dims);
    if step.target == Target::Frame
        && let Some(c) = frame_clip
    {
        rect = [
            rect[0].max(c[0]),
            rect[1].max(c[1]),
            rect[2].min(c[2]),
            rect[3].min(c[3]),
        ];
    }
    if rect[2] <= rect[0] || rect[3] <= rect[1] {
        return Some(());
    }
    if let Target::Texture(ti, tmip) = step.target {
        let covers_all = rect[0] == 0
            && rect[1] == 0
            && rect[2] == target_dims[0] as i32
            && rect[3] == target_dims[1] as i32;
        let need_zero = blend == Blend::SourceOver || !covers_all;
        let mut dst = take_compute_target(Target::Texture(ti, tmip), textures, &mut None, pool, need_zero)?;
        let res = run_draw_to_mip(step, rect, blend, &mut dst, frame, textures, images);
        put_compute_target(Target::Texture(ti, tmip), dst, textures, &mut None)?;
        return res;
    }

    match step.entry {
        1 => {
            let u = resolve_uniform(&step.bindings[2])?;
            let q = u4(resolve_uniform(&step.bindings[5])?, 0);
            let inv_scale = 1. / u[ul::DEVICE_SCALE];
            let ox = u[ul::ORIGIN_PX];
            let oy = u[ul::ORIGIN_PX + 1];
            let eval_pt = |px: i32, py: i32| {
                [
                    (px as f32 + 0.5 + ox) * inv_scale,
                    (py as f32 + 0.5 + oy) * inv_scale,
                ]
            };
            if !matches!(step.bindings[0], Binding::Frame)
                && !matches!(step.bindings[4], Binding::Frame)
            {
                let tex = resolve_tex(&step.bindings[0], None, textures, images)?;
                let sdf = resolve_tex(&step.bindings[4], None, textures, images)?;
                let ctx = GlassCtx::new(u, tex, sdf, q);
                draw_quads_to_frame(frame, rect, blend, 64, |qx, qy, _| {
                    let pts = [
                        eval_pt(qx, qy),
                        eval_pt(qx + 1, qy),
                        eval_pt(qx, qy + 1),
                        eval_pt(qx + 1, qy + 1),
                    ];
                    if ctx.sdf_ctx.is_tex
                        && !ctx.sdf_ctx.covered(pts[0])
                        && !ctx.sdf_ctx.covered(pts[1])
                        && !ctx.sdf_ctx.covered(pts[2])
                        && !ctx.sdf_ctx.covered(pts[3])
                    {
                        return [[0.; 4]; 4];
                    }
                    let ss = pts.map(|pt| ctx.sdf_ctx.eval(sdf, pt, false));
                    let fw = quad_fwidth(ss.map(|s| s[0]), EPS);
                    [
                        glass_pixel_ctx(&ctx, tex, sdf, pts[0], ss[0], fw[0]),
                        glass_pixel_ctx(&ctx, tex, sdf, pts[1], ss[1], fw[1]),
                        glass_pixel_ctx(&ctx, tex, sdf, pts[2], ss[2], fw[2]),
                        glass_pixel_ctx(&ctx, tex, sdf, pts[3], ss[3], fw[3]),
                    ]
                });
            } else {
                let ctx = {
                    let tex = resolve_tex(&step.bindings[0], Some(frame), textures, images)?;
                    let sdf = resolve_tex(&step.bindings[4], Some(frame), textures, images)?;
                    GlassCtx::new(u, tex, sdf, q)
                };
                draw_quads_staged_frame(frame, rect, blend, 64, |fref, qx, qy| {
                    let tex = resolve_tex(&step.bindings[0], Some(fref), textures, images).unwrap();
                    let sdf = resolve_tex(&step.bindings[4], Some(fref), textures, images).unwrap();
                    let pts = [
                        eval_pt(qx, qy),
                        eval_pt(qx + 1, qy),
                        eval_pt(qx, qy + 1),
                        eval_pt(qx + 1, qy + 1),
                    ];
                    let ss = pts.map(|pt| ctx.sdf_ctx.eval(sdf, pt, false));
                    let fw = quad_fwidth(ss.map(|s| s[0]), EPS);
                    [
                        glass_pixel_ctx(&ctx, tex, sdf, pts[0], ss[0], fw[0]),
                        glass_pixel_ctx(&ctx, tex, sdf, pts[1], ss[1], fw[1]),
                        glass_pixel_ctx(&ctx, tex, sdf, pts[2], ss[2], fw[2]),
                        glass_pixel_ctx(&ctx, tex, sdf, pts[3], ss[3], fw[3]),
                    ]
                });
            }
        }
        2 => {
            let u = resolve_uniform(&step.bindings[2])?;
            let v = resolve_uniform(&step.bindings[3])?;
            let q = u4(resolve_uniform(&step.bindings[5])?, 0);
            let inv_scale = 1. / u[ul::DEVICE_SCALE];
            let ox = u[ul::ORIGIN_PX];
            let oy = u[ul::ORIGIN_PX + 1];
            let eval_pt = |px: i32, py: i32| {
                [
                    (px as f32 + 0.5 + ox) * inv_scale,
                    (py as f32 + 0.5 + oy) * inv_scale,
                ]
            };
            if !matches!(step.bindings[4], Binding::Frame) {
                let sdf = resolve_tex(&step.bindings[4], None, textures, images)?;
                let sdf_ctx = SdfCtx::new(u, sdf, q);
                let tex_is_frame = matches!(step.bindings[0], Binding::Frame);
                let other_tex = if tex_is_frame {
                    None
                } else {
                    Some(resolve_tex(&step.bindings[0], None, textures, images)?)
                };
                draw_quads_to_frame(frame, rect, blend, 32, |qx, qy, old| {
                    let pts = [
                        eval_pt(qx, qy),
                        eval_pt(qx + 1, qy),
                        eval_pt(qx, qy + 1),
                        eval_pt(qx + 1, qy + 1),
                    ];
                    let load_b = |idx: usize, px: i32, py: i32| {
                        if let Some(t) = other_tex {
                            t.load(px, py)
                        } else {
                            bgra_to_rgba_f32(old[idx])
                        }
                    };
                    if sdf_ctx.is_tex
                        && !sdf_ctx.covered(pts[0])
                        && !sdf_ctx.covered(pts[1])
                        && !sdf_ctx.covered(pts[2])
                        && !sdf_ctx.covered(pts[3])
                    {
                        return [
                            load_b(0, qx, qy),
                            load_b(1, qx + 1, qy),
                            load_b(2, qx, qy + 1),
                            load_b(3, qx + 1, qy + 1),
                        ];
                    }
                    let d = pts.map(|pt| sdf_ctx.eval(sdf, pt, false)[0]);
                    let fw = quad_fwidth(d, 0.0001);
                    let coords = [(qx, qy), (qx + 1, qy), (qx, qy + 1), (qx + 1, qy + 1)];
                    std::array::from_fn(|idx| {
                        let b = load_b(idx, coords[idx].0, coords[idx].1);
                        if sdf_ctx.is_tex && !sdf_ctx.covered(pts[idx]) {
                            b
                        } else {
                            tint_pixel(v, b, d[idx], fw[idx])
                        }
                    })
                });
            } else {
                let sdf_ctx = SdfCtx::new(u, resolve_tex(&step.bindings[4], Some(frame), textures, images)?, q);
                draw_quads_staged_frame(frame, rect, blend, 32, |fref, qx, qy| {
                    let tex = resolve_tex(&step.bindings[0], Some(fref), textures, images).unwrap();
                    let sdf = resolve_tex(&step.bindings[4], Some(fref), textures, images).unwrap();
                    let pts = [
                        eval_pt(qx, qy),
                        eval_pt(qx + 1, qy),
                        eval_pt(qx, qy + 1),
                        eval_pt(qx + 1, qy + 1),
                    ];
                    let d = pts.map(|pt| sdf_ctx.eval(sdf, pt, false)[0]);
                    let fw = quad_fwidth(d, 0.0001);
                    let coords = [(qx, qy), (qx + 1, qy), (qx, qy + 1), (qx + 1, qy + 1)];
                    std::array::from_fn(|idx| {
                        let b = tex.load(coords[idx].0, coords[idx].1);
                        if sdf_ctx.is_tex && !sdf_ctx.covered(pts[idx]) {
                            b
                        } else {
                            tint_pixel(v, b, d[idx], fw[idx])
                        }
                    })
                });
            }
        }
        3 => {
            let u = resolve_uniform(&step.bindings[2])?;
            let v = resolve_uniform(&step.bindings[3])?;
            let q = u4(resolve_uniform(&step.bindings[5])?, 0);
            let inv_scale = 1. / u[ul::DEVICE_SCALE];
            let ox = u[ul::ORIGIN_PX];
            let oy = u[ul::ORIGIN_PX + 1];
            let is_linear = linear_light(u);
            let (to_lin, to_enc) = srgb_powers();
            let eval_pt = |px: i32, py: i32| {
                [
                    (px as f32 + 0.5 + ox) * inv_scale,
                    (py as f32 + 0.5 + oy) * inv_scale,
                ]
            };
            if !matches!(step.bindings[4], Binding::Frame) {
                let sdf = resolve_tex(&step.bindings[4], None, textures, images)?;
                let sdf_ctx = SdfCtx::new(u, sdf, q);
                let tex_is_frame = matches!(step.bindings[0], Binding::Frame);
                let other_tex = if tex_is_frame {
                    None
                } else {
                    Some(resolve_tex(&step.bindings[0], None, textures, images)?)
                };
                draw_quads_to_frame(frame, rect, blend, 32, |qx, qy, old| {
                    let pts = [
                        eval_pt(qx, qy),
                        eval_pt(qx + 1, qy),
                        eval_pt(qx, qy + 1),
                        eval_pt(qx + 1, qy + 1),
                    ];
                    let load_b = |idx: usize, px: i32, py: i32| {
                        if let Some(t) = other_tex {
                            t.load(px, py)
                        } else {
                            bgra_to_rgba_f32(old[idx])
                        }
                    };
                    if sdf_ctx.is_tex
                        && !sdf_ctx.covered(pts[0])
                        && !sdf_ctx.covered(pts[1])
                        && !sdf_ctx.covered(pts[2])
                        && !sdf_ctx.covered(pts[3])
                    {
                        return [
                            load_b(0, qx, qy),
                            load_b(1, qx + 1, qy),
                            load_b(2, qx, qy + 1),
                            load_b(3, qx + 1, qy + 1),
                        ];
                    }
                    let ss = pts.map(|pt| sdf_ctx.eval(sdf, pt, false));
                    let big_d = ss.map(|s| {
                        let il = 1. / (s[1] * s[1] + s[2] * s[2]).max(1e-12).sqrt();
                        let d0 = -(v[33] + s[0]);
                        if v[40] != 0. { il * d0 } else { d0 }
                    });
                    let fw = quad_fwidth(big_d, 0.0001);
                    let coords = [(qx, qy), (qx + 1, qy), (qx, qy + 1), (qx + 1, qy + 1)];
                    std::array::from_fn(|idx| {
                        let b0 = load_b(idx, coords[idx].0, coords[idx].1);
                        if sdf_ctx.is_tex && !sdf_ctx.covered(pts[idx]) {
                            b0
                        } else {
                            rim_pixel_fast(is_linear, (to_lin, to_enc), v, b0, ss[idx], big_d[idx], fw[idx])
                        }
                    })
                });
            } else {
                let sdf_ctx = SdfCtx::new(u, resolve_tex(&step.bindings[4], Some(frame), textures, images)?, q);
                draw_quads_staged_frame(frame, rect, blend, 32, |fref, qx, qy| {
                    let tex = resolve_tex(&step.bindings[0], Some(fref), textures, images).unwrap();
                    let sdf = resolve_tex(&step.bindings[4], Some(fref), textures, images).unwrap();
                    let pts = [
                        eval_pt(qx, qy),
                        eval_pt(qx + 1, qy),
                        eval_pt(qx, qy + 1),
                        eval_pt(qx + 1, qy + 1),
                    ];
                    let ss = pts.map(|pt| sdf_ctx.eval(sdf, pt, false));
                    let big_d = ss.map(|s| {
                        let il = 1. / (s[1] * s[1] + s[2] * s[2]).max(1e-12).sqrt();
                        let d0 = -(v[33] + s[0]);
                        if v[40] != 0. { il * d0 } else { d0 }
                    });
                    let fw = quad_fwidth(big_d, 0.0001);
                    let coords = [(qx, qy), (qx + 1, qy), (qx, qy + 1), (qx + 1, qy + 1)];
                    std::array::from_fn(|idx| {
                        let b0 = tex.load(coords[idx].0, coords[idx].1);
                        if sdf_ctx.is_tex && !sdf_ctx.covered(pts[idx]) {
                            b0
                        } else {
                            rim_pixel_fast(is_linear, (to_lin, to_enc), v, b0, ss[idx], big_d[idx], fw[idx])
                        }
                    })
                });
            }
        }
        4 => {
            let u = resolve_uniform(&step.bindings[2])?;
            let p = resolve_uniform(&step.bindings[6])?;
            let tex_is_frame = matches!(step.bindings[0], Binding::Frame);
            let in_place = !matches!(step.bindings[7], Binding::Frame)
                && !matches!(step.bindings[8], Binding::Frame)
                && (!tex_is_frame || (p[80] == 0. && p[81] == 0.));
            if in_place {
                let other_tex = if tex_is_frame {
                    None
                } else {
                    Some(resolve_tex(&step.bindings[0], None, textures, images)?)
                };
                let aux = resolve_tex(&step.bindings[7], None, textures, images)?;
                let noise = resolve_tex(&step.bindings[8], None, textures, images)?;
                let ctx = ControlCtx::new(u, p, aux);
                draw_rows_to_frame(frame, rect, blend, 24, |px, py, old| {
                    let dst_raw = match other_tex {
                        Some(t) => t.load((px as f32 + 0.5 + p[80]) as i32, (py as f32 + 0.5 + p[81]) as i32),
                        None => bgra_to_rgba_f32(old),
                    };
                    ctx.eval(px, py, dst_raw, aux, noise)
                });
            } else {
                let ctx = ControlCtx::new(u, p, resolve_tex(&step.bindings[7], Some(frame), textures, images)?);
                draw_rows_staged_frame(frame, rect, blend, 24, |fref, px, py| {
                    let tex = resolve_tex(&step.bindings[0], Some(fref), textures, images).unwrap();
                    let aux = resolve_tex(&step.bindings[7], Some(fref), textures, images).unwrap();
                    let noise = resolve_tex(&step.bindings[8], Some(fref), textures, images).unwrap();
                    let dst_raw = tex.load((px as f32 + 0.5 + p[80]) as i32, (py as f32 + 0.5 + p[81]) as i32);
                    ctx.eval(px, py, dst_raw, aux, noise)
                });
            }
        }
        5 | 6 => {
            let p = resolve_uniform(&step.bindings[6])?;
            let tex_is_frame = matches!(step.bindings[0], Binding::Frame);
            let in_place = !matches!(step.bindings[7], Binding::Frame)
                && (!tex_is_frame || (p[80] == 0. && p[81] == 0.));
            let is_over = step.entry == 5;
            if in_place {
                let other_tex = if tex_is_frame {
                    None
                } else {
                    Some(resolve_tex(&step.bindings[0], None, textures, images)?)
                };
                let aux = resolve_tex(&step.bindings[7], None, textures, images)?;
                let adims = aux.dims();
                draw_rows_to_frame(frame, rect, blend, 8, |px, py, old| {
                    let fpx = px as f32 + 0.5 + p[80];
                    let fpy = py as f32 + 0.5 + p[81];
                    let ax = (fpx - p[78]) as i32;
                    let ay = (fpy - p[79]) as i32;
                    let a_val = if ax >= 0 && ay >= 0 && ax < adims[0] as i32 && ay < adims[1] as i32 {
                        aux.load(ax, ay)
                    } else {
                        [0.; 4]
                    };
                    let c = scale4(a_val, p[0]);
                    if is_over {
                        let base = match other_tex {
                            Some(t) => t.load(fpx as i32, fpy as i32),
                            None => bgra_to_rgba_f32(old),
                        };
                        over4(base, c)
                    } else {
                        c
                    }
                });
            } else {
                draw_rows_staged_frame(frame, rect, blend, 8, |fref, px, py| {
                    let tex = resolve_tex(&step.bindings[0], Some(fref), textures, images).unwrap();
                    let aux = resolve_tex(&step.bindings[7], Some(fref), textures, images).unwrap();
                    let adims = aux.dims();
                    let fpx = px as f32 + 0.5 + p[80];
                    let fpy = py as f32 + 0.5 + p[81];
                    let ax = (fpx - p[78]) as i32;
                    let ay = (fpy - p[79]) as i32;
                    let a_val = if ax >= 0 && ay >= 0 && ax < adims[0] as i32 && ay < adims[1] as i32 {
                        aux.load(ax, ay)
                    } else {
                        [0.; 4]
                    };
                    let c = scale4(a_val, p[0]);
                    if is_over {
                        over4(tex.load(fpx as i32, fpy as i32), c)
                    } else {
                        c
                    }
                });
            }
        }
        7 => {
            let u = resolve_uniform(&step.bindings[2])?;
            let q = u4(resolve_uniform(&step.bindings[5])?, 0);
            let p = resolve_uniform(&step.bindings[6])?;
            let inv_scale = 1. / u[ul::DEVICE_SCALE];
            let ox = u[ul::ORIGIN_PX] + p[80];
            let oy = u[ul::ORIGIN_PX + 1] + p[81];
            let eval_pt = |px: i32, py: i32| {
                [
                    (px as f32 + 0.5 + ox) * inv_scale,
                    (py as f32 + 0.5 + oy) * inv_scale,
                ]
            };
            let tex_is_frame = matches!(step.bindings[0], Binding::Frame);
            let in_place = !matches!(step.bindings[4], Binding::Frame)
                && (!tex_is_frame || (p[80] == 0. && p[81] == 0.));
            if in_place {
                let other_tex = if tex_is_frame {
                    None
                } else {
                    Some(resolve_tex(&step.bindings[0], None, textures, images)?)
                };
                let sdf = resolve_tex(&step.bindings[4], None, textures, images)?;
                let sdf_ctx = SdfCtx::new(u, sdf, q);
                draw_quads_to_frame(frame, rect, blend, 24, |qx, qy, old| {
                    let pts = [
                        eval_pt(qx, qy),
                        eval_pt(qx + 1, qy),
                        eval_pt(qx, qy + 1),
                        eval_pt(qx + 1, qy + 1),
                    ];
                    let d = pts.map(|pt| sdf_ctx.eval(sdf, pt, false)[0]);
                    let fw = quad_fwidth(d, 0.0001);
                    let coords = [(qx, qy), (qx + 1, qy), (qx, qy + 1), (qx + 1, qy + 1)];
                    std::array::from_fn(|idx| {
                        let cov = saturate(0.5 - d[idx] / fw[idx]);
                        let src = match other_tex {
                            Some(t) => t.load(
                                (coords[idx].0 as f32 + 0.5 + p[80]) as i32,
                                (coords[idx].1 as f32 + 0.5 + p[81]) as i32,
                            ),
                            None => bgra_to_rgba_f32(old[idx]),
                        };
                        scale4(src, cov)
                    })
                });
            } else {
                let sdf_ctx = SdfCtx::new(u, resolve_tex(&step.bindings[4], Some(frame), textures, images)?, q);
                draw_quads_staged_frame(frame, rect, blend, 24, |fref, qx, qy| {
                    let tex = resolve_tex(&step.bindings[0], Some(fref), textures, images).unwrap();
                    let sdf = resolve_tex(&step.bindings[4], Some(fref), textures, images).unwrap();
                    let pts = [
                        eval_pt(qx, qy),
                        eval_pt(qx + 1, qy),
                        eval_pt(qx, qy + 1),
                        eval_pt(qx + 1, qy + 1),
                    ];
                    let d = pts.map(|pt| sdf_ctx.eval(sdf, pt, false)[0]);
                    let fw = quad_fwidth(d, 0.0001);
                    let coords = [(qx, qy), (qx + 1, qy), (qx, qy + 1), (qx + 1, qy + 1)];
                    std::array::from_fn(|idx| {
                        let cov = saturate(0.5 - d[idx] / fw[idx]);
                        let fpx = (coords[idx].0 as f32 + 0.5 + p[80]) as i32;
                        let fpy = (coords[idx].1 as f32 + 0.5 + p[81]) as i32;
                        scale4(tex.load(fpx, fpy), cov)
                    })
                });
            }
        }
        8 => {
            let u = resolve_uniform(&step.bindings[2])?;
            let q = u4(resolve_uniform(&step.bindings[5])?, 0);
            let p = resolve_uniform(&step.bindings[6])?;
            let ds = disp_scale(u);
            let inv_k = 1. / (p[22] * p[6]);
            let eval_pt = |px: i32, py: i32| {
                [
                    (px as f32 + 0.5 + p[80] + p[76]) * inv_k,
                    (py as f32 + 0.5 + p[81] + p[77]) * inv_k,
                ]
            };
            if !matches!(step.bindings[0], Binding::Frame)
                && !matches!(step.bindings[4], Binding::Frame)
                && !matches!(step.bindings[7], Binding::Frame)
            {
                let tex = resolve_tex(&step.bindings[0], None, textures, images)?;
                let sdf = resolve_tex(&step.bindings[4], None, textures, images)?;
                let aux = resolve_tex(&step.bindings[7], None, textures, images)?;
                let sdf_ctx = SdfCtx::new(u, sdf, q);
                draw_quads_to_frame(frame, rect, blend, 32, |qx, qy, _| {
                    eval_entry8_quad([qx, qy], eval_pt, &sdf_ctx, [sdf, tex, aux], p, ds)
                });
            } else {
                let sdf_ctx = SdfCtx::new(u, resolve_tex(&step.bindings[4], Some(frame), textures, images)?, q);
                draw_quads_staged_frame(frame, rect, blend, 32, |fref, qx, qy| {
                    let tex = resolve_tex(&step.bindings[0], Some(fref), textures, images).unwrap();
                    let sdf = resolve_tex(&step.bindings[4], Some(fref), textures, images).unwrap();
                    let aux = resolve_tex(&step.bindings[7], Some(fref), textures, images).unwrap();
                    eval_entry8_quad([qx, qy], eval_pt, &sdf_ctx, [sdf, tex, aux], p, ds)
                });
            }
        }
        9 => {
            let u = resolve_uniform(&step.bindings[2])?;
            let v = resolve_uniform(&step.bindings[3])?;
            let q = u4(resolve_uniform(&step.bindings[5])?, 0);
            let inv_scale = 1. / u[ul::DEVICE_SCALE];
            let ox = u[ul::ORIGIN_PX];
            let oy = u[ul::ORIGIN_PX + 1];
            let ds = disp_scale(u);
            let m = [v[0], v[1], v[2], v[3]];
            let rd = [v[16], v[17]];
            let ad = [v[10], v[11]];
            let r1r = [dot2([m[0], m[1]], rd), rd[0] * m[1] - rd[1] * m[0]];
            let r2r = [dot2([m[2], m[3]], rd), rd[0] * m[3] - rd[1] * m[2]];
            let r1a = [dot2([m[0], m[1]], ad), ad[0] * m[1] - ad[1] * m[0]];
            let r2a = [dot2([m[2], m[3]], ad), ad[0] * m[3] - ad[1] * m[2]];
            let vrect = [v[18], v[19], v[20], v[21]];
            let foreground = Foreground {
                u,
                v,
                ds,
                refraction: [r1r, r2r],
                aberration: [r1a, r2a],
                rect: vrect,
            };
            let eval_pt = |px: i32, py: i32| {
                [
                    (px as f32 + 0.5 + ox) * inv_scale,
                    (py as f32 + 0.5 + oy) * inv_scale,
                ]
            };
            if !matches!(step.bindings[0], Binding::Frame)
                && !matches!(step.bindings[4], Binding::Frame)
            {
                let tex = resolve_tex(&step.bindings[0], None, textures, images)?;
                let sdf = resolve_tex(&step.bindings[4], None, textures, images)?;
                let sdf_ctx = SdfCtx::new(u, sdf, q);
                draw_quads_to_frame(frame, rect, blend, 48, |qx, qy, _| {
                    eval_entry9_quad([qx, qy], eval_pt, &sdf_ctx, sdf, tex, &foreground)
                });
            } else {
                let sdf_ctx = SdfCtx::new(u, resolve_tex(&step.bindings[4], Some(frame), textures, images)?, q);
                draw_quads_staged_frame(frame, rect, blend, 48, |fref, qx, qy| {
                    let tex = resolve_tex(&step.bindings[0], Some(fref), textures, images).unwrap();
                    let sdf = resolve_tex(&step.bindings[4], Some(fref), textures, images).unwrap();
                    eval_entry9_quad([qx, qy], eval_pt, &sdf_ctx, sdf, tex, &foreground)
                });
            }
        }
        21 => {
            let p = resolve_uniform(&step.bindings[2])?;
            let (ox, oy) = (p[0] as i32, p[1] as i32);
            if !matches!(step.bindings[0], Binding::Frame) {
                let src = resolve_tex(&step.bindings[0], None, textures, images)?;
                draw_rows_to_frame(frame, rect, blend, 4, |px, py, _| {
                    src.load(px.wrapping_add(ox), py.wrapping_add(oy))
                });
            } else if ox == 0 && oy == 0 {
                draw_rows_to_frame(frame, rect, blend, 4, |_, _, old| bgra_to_rgba_f32(old));
            } else {
                draw_rows_staged_frame(frame, rect, blend, 4, |fref, px, py| {
                    fref.load(px.wrapping_add(ox), py.wrapping_add(oy))
                });
            }
        }
        22 => {
            let p = resolve_uniform(&step.bindings[2])?;
            let (ox, oy, alpha) = (p[0] as i32, p[1] as i32, p[2]);
            if !matches!(step.bindings[0], Binding::Frame)
                && !matches!(step.bindings[1], Binding::Frame)
            {
                let src = resolve_tex(&step.bindings[0], None, textures, images)?;
                let kept = resolve_tex(&step.bindings[1], None, textures, images)?;
                draw_rows_to_frame(frame, rect, blend, 6, |px, py, _| {
                    mix4(kept.load(px.wrapping_sub(ox), py.wrapping_sub(oy)), src.load(px, py), alpha)
                });
            } else {
                draw_rows_staged_frame(frame, rect, blend, 6, |fref, px, py| {
                    let src = resolve_tex(&step.bindings[0], Some(fref), textures, images).unwrap();
                    let kept = resolve_tex(&step.bindings[1], Some(fref), textures, images).unwrap();
                    mix4(kept.load(px.wrapping_sub(ox), py.wrapping_sub(oy)), src.load(px, py), alpha)
                });
            }
        }
        _ => return None,
    }
    Some(())
}

fn run_draw_to_mip(
    step: &Step,
    rect: [i32; 4],
    blend: Blend,
    dst: &mut Mip,
    frame: &FrameBuf,
    textures: &[TextureBuf],
    images: &[TextureBuf],
) -> Option<()> {
    match step.entry {
        1 => {
            let tex = resolve_tex(&step.bindings[0], Some(frame), textures, images)?;
            let u = resolve_uniform(&step.bindings[2])?;
            let sdf = resolve_tex(&step.bindings[4], Some(frame), textures, images)?;
            let q = u4(resolve_uniform(&step.bindings[5])?, 0);
            let inv_scale = 1. / u[ul::DEVICE_SCALE];
            let ox = u[ul::ORIGIN_PX];
            let oy = u[ul::ORIGIN_PX + 1];
            let eval_pt = |px: i32, py: i32| {
                [
                    (px as f32 + 0.5 + ox) * inv_scale,
                    (py as f32 + 0.5 + oy) * inv_scale,
                ]
            };
            let ctx = GlassCtx::new(u, tex, sdf, q);
            draw_quads_to_mip(dst, rect, blend, 64, |qx, qy| {
                let pts = [
                    eval_pt(qx, qy),
                    eval_pt(qx + 1, qy),
                    eval_pt(qx, qy + 1),
                    eval_pt(qx + 1, qy + 1),
                ];
                if ctx.sdf_ctx.is_tex
                    && !ctx.sdf_ctx.covered(pts[0])
                    && !ctx.sdf_ctx.covered(pts[1])
                    && !ctx.sdf_ctx.covered(pts[2])
                    && !ctx.sdf_ctx.covered(pts[3])
                {
                    return [[0.; 4]; 4];
                }
                let ss = pts.map(|pt| ctx.sdf_ctx.eval(sdf, pt, false));
                let fw = quad_fwidth(ss.map(|s| s[0]), EPS);
                [
                    glass_pixel_ctx(&ctx, tex, sdf, pts[0], ss[0], fw[0]),
                    glass_pixel_ctx(&ctx, tex, sdf, pts[1], ss[1], fw[1]),
                    glass_pixel_ctx(&ctx, tex, sdf, pts[2], ss[2], fw[2]),
                    glass_pixel_ctx(&ctx, tex, sdf, pts[3], ss[3], fw[3]),
                ]
            });
        }
        2 => {
            let tex = resolve_tex(&step.bindings[0], Some(frame), textures, images)?;
            let u = resolve_uniform(&step.bindings[2])?;
            let v = resolve_uniform(&step.bindings[3])?;
            let sdf = resolve_tex(&step.bindings[4], Some(frame), textures, images)?;
            let q = u4(resolve_uniform(&step.bindings[5])?, 0);
            let inv_scale = 1. / u[ul::DEVICE_SCALE];
            let ox = u[ul::ORIGIN_PX];
            let oy = u[ul::ORIGIN_PX + 1];
            let eval_pt = |px: i32, py: i32| {
                [
                    (px as f32 + 0.5 + ox) * inv_scale,
                    (py as f32 + 0.5 + oy) * inv_scale,
                ]
            };
            let sdf_ctx = SdfCtx::new(u, sdf, q);
            draw_quads_to_mip(dst, rect, blend, 32, |qx, qy| {
                let pts = [
                    eval_pt(qx, qy),
                    eval_pt(qx + 1, qy),
                    eval_pt(qx, qy + 1),
                    eval_pt(qx + 1, qy + 1),
                ];
                let d = pts.map(|pt| sdf_ctx.eval(sdf, pt, false)[0]);
                let fw = quad_fwidth(d, 0.0001);
                let coords = [(qx, qy), (qx + 1, qy), (qx, qy + 1), (qx + 1, qy + 1)];
                std::array::from_fn(|idx| {
                    let b = tex.load(coords[idx].0, coords[idx].1);
                    if sdf_ctx.is_tex && !sdf_ctx.covered(pts[idx]) {
                        b
                    } else {
                        tint_pixel(v, b, d[idx], fw[idx])
                    }
                })
            });
        }
        3 => {
            let tex = resolve_tex(&step.bindings[0], Some(frame), textures, images)?;
            let u = resolve_uniform(&step.bindings[2])?;
            let v = resolve_uniform(&step.bindings[3])?;
            let sdf = resolve_tex(&step.bindings[4], Some(frame), textures, images)?;
            let q = u4(resolve_uniform(&step.bindings[5])?, 0);
            let inv_scale = 1. / u[ul::DEVICE_SCALE];
            let ox = u[ul::ORIGIN_PX];
            let oy = u[ul::ORIGIN_PX + 1];
            let is_linear = linear_light(u);
            let (to_lin, to_enc) = srgb_powers();
            let eval_pt = |px: i32, py: i32| {
                [
                    (px as f32 + 0.5 + ox) * inv_scale,
                    (py as f32 + 0.5 + oy) * inv_scale,
                ]
            };
            let sdf_ctx = SdfCtx::new(u, sdf, q);
            draw_quads_to_mip(dst, rect, blend, 32, |qx, qy| {
                let pts = [
                    eval_pt(qx, qy),
                    eval_pt(qx + 1, qy),
                    eval_pt(qx, qy + 1),
                    eval_pt(qx + 1, qy + 1),
                ];
                let ss = pts.map(|pt| sdf_ctx.eval(sdf, pt, false));
                let big_d = ss.map(|s| {
                    let il = 1. / (s[1] * s[1] + s[2] * s[2]).max(1e-12).sqrt();
                    let d0 = -(v[33] + s[0]);
                    if v[40] != 0. { il * d0 } else { d0 }
                });
                let fw = quad_fwidth(big_d, 0.0001);
                let coords = [(qx, qy), (qx + 1, qy), (qx, qy + 1), (qx + 1, qy + 1)];
                std::array::from_fn(|idx| {
                    let b0 = tex.load(coords[idx].0, coords[idx].1);
                    if sdf_ctx.is_tex && !sdf_ctx.covered(pts[idx]) {
                        b0
                    } else {
                        rim_pixel_fast(is_linear, (to_lin, to_enc), v, b0, ss[idx], big_d[idx], fw[idx])
                    }
                })
            });
        }
        4 => {
            let tex = resolve_tex(&step.bindings[0], Some(frame), textures, images)?;
            let u = resolve_uniform(&step.bindings[2])?;
            let p = resolve_uniform(&step.bindings[6])?;
            let aux = resolve_tex(&step.bindings[7], Some(frame), textures, images)?;
            let noise = resolve_tex(&step.bindings[8], Some(frame), textures, images)?;
            let ctx = ControlCtx::new(u, p, aux);
            draw_rows_to_mip(dst, rect, blend, 24, |px, py| {
                let dst_raw = tex.load((px as f32 + 0.5 + p[80]) as i32, (py as f32 + 0.5 + p[81]) as i32);
                ctx.eval(px, py, dst_raw, aux, noise)
            });
        }
        5 | 6 => {
            let tex = resolve_tex(&step.bindings[0], Some(frame), textures, images)?;
            let p = resolve_uniform(&step.bindings[6])?;
            let aux = resolve_tex(&step.bindings[7], Some(frame), textures, images)?;
            let adims = aux.dims();
            let is_over = step.entry == 5;
            draw_rows_to_mip(dst, rect, blend, 8, |px, py| {
                let fpx = px as f32 + 0.5 + p[80];
                let fpy = py as f32 + 0.5 + p[81];
                let ax = (fpx - p[78]) as i32;
                let ay = (fpy - p[79]) as i32;
                let a_val = if ax >= 0 && ay >= 0 && ax < adims[0] as i32 && ay < adims[1] as i32 {
                    aux.load(ax, ay)
                } else {
                    [0.; 4]
                };
                let c = scale4(a_val, p[0]);
                if is_over {
                    over4(tex.load(fpx as i32, fpy as i32), c)
                } else {
                    c
                }
            });
        }
        7 => {
            let tex = resolve_tex(&step.bindings[0], Some(frame), textures, images)?;
            let u = resolve_uniform(&step.bindings[2])?;
            let sdf = resolve_tex(&step.bindings[4], Some(frame), textures, images)?;
            let q = u4(resolve_uniform(&step.bindings[5])?, 0);
            let p = resolve_uniform(&step.bindings[6])?;
            let inv_scale = 1. / u[ul::DEVICE_SCALE];
            let ox = u[ul::ORIGIN_PX] + p[80];
            let oy = u[ul::ORIGIN_PX + 1] + p[81];
            let eval_pt = |px: i32, py: i32| {
                [
                    (px as f32 + 0.5 + ox) * inv_scale,
                    (py as f32 + 0.5 + oy) * inv_scale,
                ]
            };
            let sdf_ctx = SdfCtx::new(u, sdf, q);
            draw_quads_to_mip(dst, rect, blend, 24, |qx, qy| {
                let pts = [
                    eval_pt(qx, qy),
                    eval_pt(qx + 1, qy),
                    eval_pt(qx, qy + 1),
                    eval_pt(qx + 1, qy + 1),
                ];
                let d = pts.map(|pt| sdf_ctx.eval(sdf, pt, false)[0]);
                let fw = quad_fwidth(d, 0.0001);
                let coords = [(qx, qy), (qx + 1, qy), (qx, qy + 1), (qx + 1, qy + 1)];
                std::array::from_fn(|idx| {
                    let cov = saturate(0.5 - d[idx] / fw[idx]);
                    let fpx = (coords[idx].0 as f32 + 0.5 + p[80]) as i32;
                    let fpy = (coords[idx].1 as f32 + 0.5 + p[81]) as i32;
                    scale4(tex.load(fpx, fpy), cov)
                })
            });
        }
        8 => {
            let tex = resolve_tex(&step.bindings[0], Some(frame), textures, images)?;
            let u = resolve_uniform(&step.bindings[2])?;
            let sdf = resolve_tex(&step.bindings[4], Some(frame), textures, images)?;
            let q = u4(resolve_uniform(&step.bindings[5])?, 0);
            let p = resolve_uniform(&step.bindings[6])?;
            let aux = resolve_tex(&step.bindings[7], Some(frame), textures, images)?;
            let ds = disp_scale(u);
            let inv_k = 1. / (p[22] * p[6]);
            let eval_pt = |px: i32, py: i32| {
                [
                    (px as f32 + 0.5 + p[80] + p[76]) * inv_k,
                    (py as f32 + 0.5 + p[81] + p[77]) * inv_k,
                ]
            };
            let sdf_ctx = SdfCtx::new(u, sdf, q);
            draw_quads_to_mip(dst, rect, blend, 32, |qx, qy| {
                eval_entry8_quad([qx, qy], eval_pt, &sdf_ctx, [sdf, tex, aux], p, ds)
            });
        }
        9 => {
            let tex = resolve_tex(&step.bindings[0], Some(frame), textures, images)?;
            let u = resolve_uniform(&step.bindings[2])?;
            let v = resolve_uniform(&step.bindings[3])?;
            let sdf = resolve_tex(&step.bindings[4], Some(frame), textures, images)?;
            let q = u4(resolve_uniform(&step.bindings[5])?, 0);
            let inv_scale = 1. / u[ul::DEVICE_SCALE];
            let ox = u[ul::ORIGIN_PX];
            let oy = u[ul::ORIGIN_PX + 1];
            let ds = disp_scale(u);
            let m = [v[0], v[1], v[2], v[3]];
            let rd = [v[16], v[17]];
            let ad = [v[10], v[11]];
            let r1r = [dot2([m[0], m[1]], rd), rd[0] * m[1] - rd[1] * m[0]];
            let r2r = [dot2([m[2], m[3]], rd), rd[0] * m[3] - rd[1] * m[2]];
            let r1a = [dot2([m[0], m[1]], ad), ad[0] * m[1] - ad[1] * m[0]];
            let r2a = [dot2([m[2], m[3]], ad), ad[0] * m[3] - ad[1] * m[2]];
            let vrect = [v[18], v[19], v[20], v[21]];
            let foreground = Foreground {
                u,
                v,
                ds,
                refraction: [r1r, r2r],
                aberration: [r1a, r2a],
                rect: vrect,
            };
            let eval_pt = |px: i32, py: i32| {
                [
                    (px as f32 + 0.5 + ox) * inv_scale,
                    (py as f32 + 0.5 + oy) * inv_scale,
                ]
            };
            let sdf_ctx = SdfCtx::new(u, sdf, q);
            draw_quads_to_mip(dst, rect, blend, 48, |qx, qy| {
                eval_entry9_quad([qx, qy], eval_pt, &sdf_ctx, sdf, tex, &foreground)
            });
        }
        21 => {
            let src = resolve_tex(&step.bindings[0], Some(frame), textures, images)?;
            let p = resolve_uniform(&step.bindings[2])?;
            let (ox, oy) = (p[0] as i32, p[1] as i32);
            draw_rows_to_mip(dst, rect, blend, 4, |px, py| {
                src.load(px.wrapping_add(ox), py.wrapping_add(oy))
            });
        }
        22 => {
            let src = resolve_tex(&step.bindings[0], Some(frame), textures, images)?;
            let kept = resolve_tex(&step.bindings[1], Some(frame), textures, images)?;
            let p = resolve_uniform(&step.bindings[2])?;
            let (ox, oy, alpha) = (p[0] as i32, p[1] as i32, p[2]);
            draw_rows_to_mip(dst, rect, blend, 6, |px, py| {
                mix4(kept.load(px.wrapping_sub(ox), py.wrapping_sub(oy)), src.load(px, py), alpha)
            });
        }
        _ => return None,
    }
    Some(())
}

impl Painter<'_> {
    pub(super) fn lens(
        &self,
        image: &mut PictureLayer,
        bytes: &[u8],
        clip: Edges,
    ) -> Result<bool, PaintError> {
        let program = decode(bytes).ok_or(Error::Effect)?;
        if self.flat_frost {
            return Ok(false);
        }
        if !clip.positive() {
            return Ok(true);
        }
        let full_edges = self.screen().unwrap_or_else(|| super::glass::edges(image.area()));
        let full = [
            (full_edges.right - full_edges.left).max(0.) as usize,
            (full_edges.bottom - full_edges.top).max(0.) as usize,
        ];
        if full[0] == 0 || full[1] == 0 {
            return Ok(true);
        }
        let mut draw_bounds: Option<Edges> = None;
        for step in &program.steps {
            if step.target == Target::Frame
                && let StepKind::Draw { area: Some([x, y, w, h]), .. } = step.kind
            {
                let rect = Edges {
                    left: f64::from(x.floor()),
                    top: f64::from(y.floor()),
                    right: f64::from((x + w).ceil()),
                    bottom: f64::from((y + h).ceil()),
                };
                draw_bounds = Some(match draw_bounds {
                    Some(old) => Edges {
                        left: old.left.min(rect.left),
                        top: old.top.min(rect.top),
                        right: old.right.max(rect.right),
                        bottom: old.bottom.max(rect.bottom),
                    },
                    None => rect,
                });
            }
        }
        let Some(draw_bounds) = draw_bounds else {
            return Ok(true);
        };
        let draw_part = draw_bounds
            .intersect(crate::software::glass::edges(image.area()))
            .intersect(full_edges)
            .intersect(clip);
        if !draw_part.positive() {
            return Ok(true);
        }
        let work_rect = Edges {
            left: (f64::from(program.bounds[0]).floor() - 2.).min(draw_bounds.left),
            top: (f64::from(program.bounds[1]).floor() - 2.).min(draw_bounds.top),
            right: (f64::from(program.bounds[0] + program.bounds[2]).ceil() + 2.).max(draw_bounds.right),
            bottom: (f64::from(program.bounds[1] + program.bounds[3]).ceil() + 2.).max(draw_bounds.bottom),
        }
        .intersect(full_edges);
        if !work_rect.positive() {
            return Ok(true);
        }
        let merged;
        let backdrop = if self.behind.is_some() {
            let Some(layer) = self.below(image, work_rect)? else {
                return Ok(false);
            };
            merged = layer;
            &merged
        } else {
            &*image
        };
        let src_area = backdrop.area();
        let left = work_rect.left as i64;
        let top = work_rect.top as i64;
        let width = (work_rect.right as i64 - left) as usize;
        let height = (work_rect.bottom as i64 - top) as usize;
        let stride = (src_area.columns.end - src_area.columns.start) as usize;
        let src = backdrop.bgra();
        let mut bgra = vec![0u8; width * height * 4];
        let copy_x0 = (src_area.columns.start - left).clamp(0, width as i64) as usize;
        let copy_x1 = (src_area.columns.end - left).clamp(0, width as i64) as usize;
        let copy_y0 = (src_area.rows.start - top).clamp(0, height as i64) as usize;
        let copy_y1 = (src_area.rows.end - top).clamp(0, height as i64) as usize;
        if copy_x0 < copy_x1 && copy_y0 < copy_y1 {
            let sx0 = (left + copy_x0 as i64 - src_area.columns.start) as usize;
            let row_bytes = (copy_x1 - copy_x0) * 4;
            for y in copy_y0..copy_y1 {
                let sy = (top + y as i64 - src_area.rows.start) as usize;
                let src_off = (sy * stride + sx0) * 4;
                let dst_off = (y * width + copy_x0) * 4;
                bgra[dst_off..dst_off + row_bytes]
                    .copy_from_slice(&src[src_off..src_off + row_bytes]);
            }
        }
        let mut frame = FrameBuf {
            full,
            origin: [left as i32, top as i32],
            width,
            height,
            bgra,
        };
        let mut pool: Vec<Mip> = Vec::new();
        let mut images = Vec::with_capacity(program.images.len());
        for def in &program.images {
            let buf = match &def.content {
                ImageContent::Pixels(bytes) => TextureBuf::from_bytes(def.desc, bytes),
                ImageContent::Steps { textures, steps } => {
                    let mut inner_textures: Vec<_> =
                        textures.iter().copied().map(TextureBuf::lazy).collect();
                    let inner_last = compute_last_uses(steps, inner_textures.len());
                    let mut out = TextureBuf::lazy(def.desc);
                    for (sidx, step) in steps.iter().enumerate() {
                        run_compute(step, None, &mut inner_textures, &images, Some(&mut out), &mut pool)
                            .ok_or(Error::Effect)?;
                        for (ti, &last) in inner_last.iter().enumerate() {
                            if last == Some(sidx) {
                                release_texture(&mut inner_textures[ti], &mut pool);
                            }
                        }
                    }
                    for tex in &mut inner_textures {
                        release_texture(tex, &mut pool);
                    }
                    for mip in &mut out.mips {
                        ensure_mip(mip, &mut pool, true);
                    }
                    out
                }
            };
            images.push(buf);
        }
        let write_rect = Edges {
            left: draw_part.left.floor(),
            top: draw_part.top.floor(),
            right: draw_part.right.ceil(),
            bottom: draw_part.bottom.ceil(),
        };
        let wl = write_rect.left as i64;
        let wt = write_rect.top as i64;
        let ww = (write_rect.right as i64 - wl) as usize;
        let wh = (write_rect.bottom as i64 - wt) as usize;
        let clip_rect = [
            wl as i32,
            wt as i32,
            (wl + ww as i64) as i32,
            (wt + wh as i64) as i32,
        ];
        let last_shifted = program.steps.iter().rposition(reads_frame_beyond_clip);
        let tex_last = compute_last_uses(&program.steps, program.textures.len());
        let mut textures: Vec<_> = program.textures.iter().copied().map(TextureBuf::lazy).collect();
        for (idx, step) in program.steps.iter().enumerate() {
            match step.kind {
                StepKind::Compute { .. } => {
                    run_compute(step, Some(&frame), &mut textures, &images, None, &mut pool)
                        .ok_or(Error::Effect)?;
                }
                StepKind::Draw { .. } => {
                    let step_clip = if last_shifted.is_none_or(|last| idx > last) {
                        Some(clip_rect)
                    } else {
                        None
                    };
                    run_draw(step, &mut frame, &mut textures, &images, step_clip, &mut pool)
                        .ok_or(Error::Effect)?;
                }
            }
            for (ti, &last) in tex_last.iter().enumerate() {
                if last == Some(idx) {
                    release_texture(&mut textures[ti], &mut pool);
                }
            }
        }
        if draw_part == write_rect {
            let area = Area {
                columns: wl..wl + ww as i64,
                rows: wt..wt + wh as i64,
            };
            let fx = (wl - left) as usize;
            let fy = (wt - top) as usize;
            let start_off = (fy * width + fx) * 4;
            image
                .ink()
                .canvas_mut()
                .replace_rect(&area, &frame.bgra[start_off..], width);
        } else {
            let mut layer = PictureLayer::covering(write_rect.points(1.))?;
            if wl == left && wt == top && ww == width && wh == height {
                layer.ink().canvas_mut().replace_bytes(&frame.bgra);
            } else {
                let mut out_bgra = vec![0u8; ww * wh * 4];
                let fx = (wl - left) as usize;
                let row_bytes = ww * 4;
                for y in 0..wh {
                    let fy = (wt + y as i64 - top) as usize;
                    let src_off = (fy * width + fx) * 4;
                    let dst_off = y * row_bytes;
                    out_bgra[dst_off..dst_off + row_bytes]
                        .copy_from_slice(&frame.bgra[src_off..src_off + row_bytes]);
                }
                layer.ink().canvas_mut().replace_bytes(&out_bgra);
            }
            let coverage = polygon_coverage(&[corners(draw_part)], false, layer.area());
            layer.ink().canvas_mut().keep(&coverage);
            image.composite(&layer, 1.)?;
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Frame,
        drawing::{GlassStyle, SegmentTitles, TabLook},
        geometry::Affine,
        list::DisplayList,
        runtime::{Display, RuntimeFrame},
        scene_lens::{Coverage, Panel, group_program, program, program_with_path, segment_program, tab_programs},
    };
    use loom_pixels::Image;

    #[test]
    fn a_frame_copy_keeps_pixels_sampled_outside_the_final_clip() {
        use loom_glass::program as glass;

        let mut program = glass::Program::default();
        program.bounds = [0., 0., 3., 1.];
        program.textures.push(glass::Texture {
            width: 3,
            height: 1,
            format: glass::Format::Rgba8Unorm,
            mips: 1,
        });
        for (source, target, offset, blend) in [
            (glass::Binding::Frame, glass::Target::Frame, 0., glass::Blend::SourceOver),
            (glass::Binding::Frame, glass::Target::Texture(0, 0), 0., glass::Blend::Replace),
            (glass::Binding::Texture(0), glass::Target::Frame, 1., glass::Blend::Replace),
        ] {
            let step = program.step(
                glass::Shader::Opacity,
                glass::Entry::KeepFrag,
                target,
                glass::Action::Draw {
                    blend,
                    first: 0,
                    count: 4,
                    area: Some(program.bounds),
                },
                &[source, source, glass::Binding::Uniform(&[offset, 0., 0., 0.])],
            );
            program.steps.push(step);
        }
        let display = Display::default();
        let painter = Painter {
            list: DisplayList::default(),
            runtime: RuntimeFrame { display: &display, resources: &() },
            glyphs: None,
            pictures: None,
            shades: None,
            scale: 1.,
            page_scale: 1.,
            fade: 1.,
            effects: true,
            rounded_clip: false,
            transformed: false,
            placed: false,
            moved: Affine::IDENTITY,
            projected: false,
            depth: 0,
            flat_frost: false,
            behind: None,
        };
        let mut image = PictureLayer::covering(Frame { x: 0., y: 0., width: 3., height: 1. }).unwrap();
        image.ink().canvas_mut().replace_bytes(&[1, 0, 0, 255, 2, 0, 0, 128, 3, 0, 0, 255]);
        let clip = Edges { left: 0., top: 0., right: 1., bottom: 1. };
        assert!(painter.lens(&mut image, &program.encoded().unwrap(), clip).unwrap());
        assert_eq!(image.bgra(), &[3, 0, 0, 192, 2, 0, 0, 128, 3, 0, 0, 255]);
    }

    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            self.0
        }
        fn f32(&mut self, lo: f32, hi: f32) -> f32 {
            let t = (self.next() >> 40) as f32 / ((1u32 << 24) as f32);
            lo + (hi - lo) * t
        }
    }

    fn ref_supercircle_sdf(q: [f32; 2], h: [f32; 2], r: f32, s: [f32; 2]) -> [f32; 3] {
        let ra = r.abs();
        let big_r = ra * 1.528665;
        let e = [
            mix(big_r, ra, s[0].max(s[1])) + (q[0] - h[0]),
            mix(big_r, ra, s[0].max(s[1])) + (q[1] - h[1]),
        ];
        let n = unit([e[0].max(0.), e[1].max(0.)]);
        let ax = if e[0] > e[1] { [1., 0.] } else { [0., 1.] };
        let g = if n[0] + n[1] > 0. { n } else { ax };
        if big_r == 0. {
            return [e[0].max(e[1]).min(0.), g[0], g[1]];
        }
        let u = [
            ((q[0] - h[0] + big_r) / big_r).max(0.),
            ((q[1] - h[1] + big_r) / big_r).max(0.),
        ];
        let big_l = dot2(u, u).sqrt();
        let mx = u[0].max(u[1]);
        let t = if mx == 0. {
            0.
        } else {
            saturate(u[0].min(u[1]) / mx.max(1e-30))
        };
        let poly = (((3.15601 - t * 0.926054) * t - 3.64122) * t + 1.26803) * t + 0.268531;
        let a = (big_l + 1.) - 1. / (1. - ((t * t) * saturate(big_l)) * poly);
        let w2 = [
            (u[0] * 1.528665 - 0.528665).max(0.),
            (u[1] * 1.528665 - 0.528665).max(0.),
        ];
        let b = dot2(w2, w2).sqrt() * 0.65416557 + 0.34583443;
        let sg = if u[1] > u[0] { 1. } else { -1. };
        let wb = saturate((0.5 - sg) + sg * t);
        let m = mix(mix(a, b, s[0]), mix(a, b, s[1]), wb) - 1.;
        [e[0].max(e[1]).min(0.) + big_r * m, g[0], g[1]]
    }

    fn ref_shape_sdf(u: &[f32], q: [f32; 2], b: usize, rounded: bool) -> [f32; 4] {
        let arg = u4(u, b + 4);
        let arg2 = u4(u, b + 8);
        let tr = u4(u, ul::SDF_TR);
        let mut mode = arg[2] as i32;
        if rounded {
            mode = mode.wrapping_abs() | 4;
        }
        let sg = signs(q);
        if mode < 4 {
            let e = [q[0].abs() - arg[0], q[1].abs() - arg[1]];
            let ax = if e[0] > e[1] { [1., 0.] } else { [0., 1.] };
            return sdf_finish(e[0].max(e[1]), [ax[0] * sg[0], ax[1] * sg[1]], q, arg, tr);
        }
        let r = ref_supercircle_sdf([q[0].abs(), q[1].abs()], [arg[0], arg[1]], arg2[2], [arg2[0], arg2[1]]);
        sdf_finish(r[0], [r[1] * sg[0], r[2] * sg[1]], q, arg, tr)
    }

    fn ref_scene_sdf(u: &[f32], sdf: TexRef<'_>, q: [f32; 4], point: [f32; 2], rounded: bool) -> [f32; 4] {
        if sdf.dims()[0] > 1 {
            let uv = [(point[0] - q[0]) / q[2], 1. - (point[1] - q[1]) / q[3]];
            return sdf.sample_level(uv, 0.);
        }
        let mut pt = point;
        let xform = u4(u, ul::SHAPE_XFORM);
        if xform[2] > 0. {
            pt = [
                xform[0] + (pt[0] - xform[0]) / xform[2],
                xform[1] + (pt[1] - xform[1]) / xform[3],
            ];
        }
        let eval_el = |i: usize| {
            let b = ul::ELEMENTS + i * ul::ELEMENT_STRIDE;
            let center = u2(u, b);
            let diff = [pt[0] - center[0], pt[1] - center[1]];
            let stretch = u2(u, b + 2);
            if stretch[0] <= 0. {
                return ref_shape_sdf(u, diff, b, rounded);
            }
            let shape = ref_shape_sdf(u, [diff[0] / stretch[0], diff[1] / stretch[1]], b, rounded);
            let normal = [shape[1] / stretch[0], shape[2] / stretch[1]];
            let size = dot2(normal, normal).sqrt();
            if size < 0.25 {
                shape
            } else {
                [shape[0] / size, normal[0] / size, normal[1] / size, 1.]
            }
        };
        let mut f = eval_el(0);
        let n = u[ul::ELEMENT_COUNT] as usize;
        for i in 1..n {
            f = sdf_union(f, eval_el(i), u[ul::SMOOTHNESS]);
        }
        f
    }

    #[test]
    fn randomized_supercircle_and_sdf_ctx_match_reference_bit_for_bit() {
        let mut rng = Rng(0x1234_5678_9abc_def0);
        let dummy = TextureBuf {
            mips: vec![Mip::new(1, 1, Format::Rgba16F)],
        };
        let dummy_ref = TexRef::Texture(&dummy);
        for case in 0..160 {
            let mut u = vec![0.0f32; 332];
            let n = (rng.next() % 6) as usize + 1;
            u[ul::ELEMENT_COUNT] = n as f32;
            u[ul::SMOOTHNESS] = rng.f32(0., 24.);
            u[ul::SDF_TR] = 1.;
            u[ul::SDF_TR + 1] = 0.;
            u[ul::SDF_TR + 2] = 0.;
            u[ul::SDF_TR + 3] = 1.;
            if rng.next().is_multiple_of(2) {
                u[ul::SHAPE_XFORM] = rng.f32(-40., 40.);
                u[ul::SHAPE_XFORM + 1] = rng.f32(-40., 40.);
                u[ul::SHAPE_XFORM + 2] = rng.f32(0.5, 2.0);
                u[ul::SHAPE_XFORM + 3] = rng.f32(0.5, 2.0);
            }
            for i in 0..n {
                let b = ul::ELEMENTS + i * ul::ELEMENT_STRIDE;
                u[b] = rng.f32(-100., 100.);
                u[b + 1] = rng.f32(-100., 100.);
                if rng.next().is_multiple_of(3) {
                    u[b + 2] = rng.f32(0.5, 2.0);
                    u[b + 3] = rng.f32(0.5, 2.0);
                }
                u[b + 4] = rng.f32(4., 80.);
                u[b + 5] = rng.f32(4., 80.);
                u[b + 6] = if rng.next().is_multiple_of(3) { 0. } else { 4. };
                u[b + 7] = rng.f32(0., 1.);
                u[b + 8] = rng.f32(0., 1.);
                u[b + 9] = rng.f32(0., 1.);
                u[b + 10] = if rng.next().is_multiple_of(5) { 0. } else { rng.f32(1., 30.) };
            }
            let ctx = SdfCtx::new(&u, dummy_ref, [0., 0., 1., 1.]);
            for _ in 0..24 {
                let pt = [rng.f32(-150., 150.), rng.f32(-150., 150.)];
                for rounded in [false, true] {
                    let got = ctx.eval(dummy_ref, pt, rounded);
                    let want = ref_scene_sdf(&u, dummy_ref, [0., 0., 1., 1.], pt, rounded);
                    for c in 0..4 {
                        assert_eq!(
                            got[c].to_bits(),
                            want[c].to_bits(),
                            "sdf mismatch case={case} pt={pt:?} rounded={rounded} ch={c}: {got:?} vs {want:?}"
                        );
                    }
                }
            }
        }
    }

    struct RefFrame {
        full: [usize; 2],
        origin: [i32; 2],
        width: usize,
        height: usize,
        rgba: Vec<u8>,
    }

    impl RefFrame {
        fn get_clamped(&self, x: i32, y: i32) -> [f32; 4] {
            let lx = x.wrapping_sub(self.origin[0]).clamp(0, self.width as i32 - 1) as usize;
            let ly = y.wrapping_sub(self.origin[1]).clamp(0, self.height as i32 - 1) as usize;
            let i = (ly * self.width + lx) * 4;
            [
                f32::from(self.rgba[i]) / 255.,
                f32::from(self.rgba[i + 1]) / 255.,
                f32::from(self.rgba[i + 2]) / 255.,
                f32::from(self.rgba[i + 3]) / 255.,
            ]
        }

        fn load(&self, x: i32, y: i32) -> [f32; 4] {
            if x < 0 || y < 0 || x >= self.full[0] as i32 || y >= self.full[1] as i32 {
                return [0.; 4];
            }
            let lx = x - self.origin[0];
            let ly = y - self.origin[1];
            if lx < 0 || ly < 0 || lx >= self.width as i32 || ly >= self.height as i32 {
                return [0.; 4];
            }
            let i = (ly as usize * self.width + lx as usize) * 4;
            [
                f32::from(self.rgba[i]) / 255.,
                f32::from(self.rgba[i + 1]) / 255.,
                f32::from(self.rgba[i + 2]) / 255.,
                f32::from(self.rgba[i + 3]) / 255.,
            ]
        }

        fn sample_linear(&self, uv: [f32; 2]) -> [f32; 4] {
            let u = uv[0].clamp(0., 1.) * self.full[0] as f32 - 0.5;
            let v = uv[1].clamp(0., 1.) * self.full[1] as f32 - 0.5;
            let ix = u.floor() as i32;
            let iy = v.floor() as i32;
            let fx = u - ix as f32;
            let fy = v - iy as f32;
            let w = self.full[0] as i32 - 1;
            let h = self.full[1] as i32 - 1;
            let x0 = ix.clamp(0, w);
            let x1 = (ix + 1).clamp(0, w);
            let y0 = iy.clamp(0, h);
            let y1 = (iy + 1).clamp(0, h);
            mix4(
                mix4(self.get_clamped(x0, y0), self.get_clamped(x1, y0), fx),
                mix4(self.get_clamped(x0, y1), self.get_clamped(x1, y1), fx),
                fy,
            )
        }

        fn store(&mut self, x: i32, y: i32, v: [f32; 4], blend: Blend) {
            let lx = x - self.origin[0];
            let ly = y - self.origin[1];
            if lx < 0 || ly < 0 || lx >= self.width as i32 || ly >= self.height as i32 {
                return;
            }
            let i = (ly as usize * self.width + lx as usize) * 4;
            let out = match blend {
                Blend::Replace => v,
                Blend::SourceOver => {
                    let s = v.map(|c| c.clamp(0., 1.));
                    let inv = 1. - s[3];
                    [
                        s[0] + f32::from(self.rgba[i]) / 255. * inv,
                        s[1] + f32::from(self.rgba[i + 1]) / 255. * inv,
                        s[2] + f32::from(self.rgba[i + 2]) / 255. * inv,
                        s[3] + f32::from(self.rgba[i + 3]) / 255. * inv,
                    ]
                }
            };
            self.rgba[i] = to_u8(out[0]);
            self.rgba[i + 1] = to_u8(out[1]);
            self.rgba[i + 2] = to_u8(out[2]);
            self.rgba[i + 3] = to_u8(out[3]);
        }
    }

    #[derive(Clone, Copy)]
    enum RefTex<'a> {
        Frame(&'a RefFrame),
        Texture(&'a TextureBuf),
        Mip(&'a Mip),
    }

    impl RefTex<'_> {
        fn dims(self) -> [usize; 2] {
            match self {
                Self::Frame(f) => f.full,
                Self::Texture(t) => t.dims(),
                Self::Mip(m) => [m.width, m.height],
            }
        }
        fn load(self, x: i32, y: i32) -> [f32; 4] {
            match self {
                Self::Frame(f) => f.load(x, y),
                Self::Texture(t) => t.load(x, y, 0),
                Self::Mip(m) => m.load(x, y),
            }
        }
        fn load_clamped(self, x: i32, y: i32) -> [f32; 4] {
            match self {
                Self::Frame(f) => f.get_clamped(
                    x.clamp(0, f.full[0] as i32 - 1),
                    y.clamp(0, f.full[1] as i32 - 1),
                ),
                Self::Texture(t) => t.mips[0].load_clamped(x, y),
                Self::Mip(m) => m.load_clamped(x, y),
            }
        }
        fn sample_level(self, uv: [f32; 2], lod: f32) -> [f32; 4] {
            match self {
                Self::Frame(f) => f.sample_linear(uv),
                Self::Texture(t) => t.sample_level(uv, lod),
                Self::Mip(m) => m.sample_linear(uv),
            }
        }
    }

    fn ref_resolve_tex<'a>(
        binding: &Binding,
        frame: Option<&'a RefFrame>,
        textures: &'a [TextureBuf],
        images: &'a [TextureBuf],
    ) -> Option<RefTex<'a>> {
        match *binding {
            Binding::Frame => Some(RefTex::Frame(frame?)),
            Binding::Texture(i) => Some(RefTex::Texture(textures.get(i)?)),
            Binding::TextureMip(i, mip) => Some(RefTex::Mip(textures.get(i)?.mips.get(mip as usize)?)),
            Binding::Image(i) => Some(RefTex::Texture(images.get(i)?)),
            _ => None,
        }
    }

    fn ref_new_tex(desc: TextureDesc) -> TextureBuf {
        TextureBuf {
            mips: (0..desc.mips)
                .map(|mip| {
                    Mip::new(
                        (desc.width >> mip).max(1) as usize,
                        (desc.height >> mip).max(1) as usize,
                        desc.format,
                    )
                })
                .collect(),
        }
    }

    fn ref_flood_alpha(mask: RefTex<'_>, x: i32, y: i32) -> f32 {
        let dims = mask.dims();
        if x < 0 || y < 0 || x >= dims[0] as i32 || y >= dims[1] as i32 {
            0.
        } else {
            half_round(mask.load(x, y)[0])
        }
    }

    fn ref_flood_seed(seeds: RefTex<'_>, x: i32, y: i32) -> [u32; 2] {
        let dims = seeds.dims();
        if x < 0 || y < 0 || x >= dims[0] as i32 || y >= dims[1] as i32 {
            [0, 0]
        } else {
            let v = seeds.load(x, y).map(|c| (c * 255.).round() as u32);
            [v[0] + (v[1] << 8), v[2] + (v[3] << 8)]
        }
    }

    fn ref_run_compute(
        step: &Step,
        frame: Option<&RefFrame>,
        textures: &mut [TextureBuf],
        images: &[TextureBuf],
        image_out: Option<&mut TextureBuf>,
    ) -> Option<()> {
        let target_mip = match step.target {
            Target::Texture(i, mip) => textures.get(i)?.mips.get(mip as usize)?,
            Target::Image => image_out.as_ref()?.mips.first()?,
            Target::Frame => return None,
        };
        let target_dims = [target_mip.width, target_mip.height];
        let target_format = target_mip.format();
        let StepKind::Compute { workgroups } = step.kind else {
            return None;
        };
        let max_x = ((workgroups[0] as usize) * 8).min(target_dims[0]);
        let max_y = ((workgroups[1] as usize) * 8).min(target_dims[1]);
        let mut dst = Mip::new(target_dims[0], target_dims[1], target_format);
        match step.entry {
            10 => {
                let src = ref_resolve_tex(&step.bindings[0], frame, textures, images)?;
                let p = resolve_uniform(&step.bindings[2])?;
                let lim_x = (p[2] as usize).min(max_x);
                let lim_y = (p[3] as usize).min(max_y);
                let cpx = p[4];
                let u0 = [p[0], p[1]];
                let dims = src.dims();
                let size = [dims[0] as f32, dims[1] as f32];
                let corner = [p[9], p[10]];
                let low = [(u0[0] * cpx).max(0.) + 0.5, (u0[1] * cpx).max(0.) + 0.5];
                let hi = [p[6] - 0.5, p[7] - 0.5];
                let o = if cpx == 3. { 0.816_496_55 } else { 0.25 * cpx };
                let oy = if p[8] > 0.5 { -o } else { o };
                for y in 0..lim_y {
                    let py = u0[1] * cpx + 0.5 * cpx + cpx * y as f32;
                    for x in 0..lim_x {
                        let px = u0[0] * cpx + 0.5 * cpx + cpx * x as f32;
                        let val = if p[5] < 0.5 {
                            let q = [
                                (px.max(low[0]).min(hi[0]) - corner[0]) / size[0],
                                (py.max(low[1]).min(hi[1]) - corner[1]) / size[1],
                            ];
                            src.sample_level(q, 0.)
                        } else {
                            let bx = px - corner[0];
                            let by = py - corner[1];
                            let a = src.sample_level([(bx - o) / size[0], (by + oy) / size[1]], 0.);
                            let b = src.sample_level([(bx + o) / size[0], (by + oy) / size[1]], 0.);
                            let c = src.sample_level([(bx - o) / size[0], (by - oy) / size[1]], 0.);
                            let d = src.sample_level([(bx + o) / size[0], (by - oy) / size[1]], 0.);
                            scale4(add4(add4(a, b), add4(c, d)), 0.25)
                        };
                        dst.store(x, y, val);
                    }
                }
            }
            11 | 12 => {
                let src = ref_resolve_tex(&step.bindings[0], frame, textures, images)?;
                let p = resolve_uniform(&step.bindings[2])?;
                let (p0, p1) = (p[0] as i32, p[1] as i32);
                let (hi_x, hi_y) = (p[2] as i32, p[3] as i32);
                let (w, h) = (p[4] as i32, p[5] as i32);
                let mode = p[6] as i32;
                let flip = p[7] as i32 != 0;
                let src_h = p[8] as i32;
                let fetch = |tx: i32, ty: i32| -> [f32; 4] {
                    let (qx, qy) = (tx.wrapping_add(p0), ty.wrapping_add(p1));
                    if mode == 0 && (qx < 0 || qy < 0 || qx > hi_x || qy > hi_y) {
                        return [0.; 4];
                    }
                    let at_x = if mode == 2 {
                        let lx = qx.wrapping_abs();
                        (if lx > hi_x { hi_x.wrapping_mul(2).wrapping_sub(lx) } else { lx }).max(0).min(hi_x)
                    } else {
                        qx.max(0).min(hi_x)
                    };
                    let at_y = if mode == 2 {
                        let ly = qy.wrapping_abs();
                        (if ly > hi_y { hi_y.wrapping_mul(2).wrapping_sub(ly) } else { ly }).max(0).min(hi_y)
                    } else {
                        qy.max(0).min(hi_y)
                    };
                    let sy = if flip { src_h.wrapping_sub(1).wrapping_sub(at_y) } else { at_y };
                    src.load(at_x, sy)
                };
                let lim_x = (w.max(0) as usize).min(max_x);
                let lim_y = (h.max(0) as usize).min(max_y);
                if step.entry == 11 {
                    for y in 0..lim_y {
                        let sy = if flip { h.wrapping_sub(1).wrapping_sub(y as i32) } else { y as i32 };
                        for x in 0..lim_x {
                            dst.store(x, y, fetch(x as i32, sy));
                        }
                    }
                } else {
                    const RINGS: [[i32; 2]; 12] = [
                        [-1, 0], [0, -1], [1, 0], [0, 1],
                        [1, -1], [-1, -1], [-1, 1], [1, 1],
                        [-2, 0], [0, -2], [2, 0], [0, 2],
                    ];
                    let box_tap = |sx: i32, sy: i32| {
                        let (tx, ty) = (sx.wrapping_mul(2), sy.wrapping_mul(2));
                        scale4(
                            add4(
                                add4(
                                    add4(fetch(tx, ty.wrapping_add(1)), fetch(tx.wrapping_add(1), ty.wrapping_add(1))),
                                    fetch(tx.wrapping_add(1), ty),
                                ),
                                fetch(tx, ty),
                            ),
                            0.25,
                        )
                    };
                    let taps = if w > 0 { 12 } else { 0 };
                    for y in 0..lim_y {
                        let sy = if flip { h.wrapping_sub(1).wrapping_sub(y as i32) } else { y as i32 };
                        for x in 0..lim_x {
                            let sx = x as i32;
                            let mut rings = [[0.0f32; 4]; 3];
                            for (i, &[ox, oy]) in RINGS[..taps].iter().enumerate() {
                                rings[i >> 2] = add4(rings[i >> 2], box_tap(sx.wrapping_add(ox), sy.wrapping_add(oy)));
                            }
                            dst.store(x, y, diamond(box_tap(sx, sy), rings[0], rings[1], rings[2]));
                        }
                    }
                }
            }
            13 => {
                let src = ref_resolve_tex(&step.bindings[0], frame, textures, images)?;
                let p = resolve_uniform(&step.bindings[2])?;
                let lim_x = (p[0] as usize).min(max_x);
                let lim_y = (p[1] as usize).min(max_y);
                let flip = p[4] > 0.5;
                let tap = |bx: f32, by: f32, ox: f32, oy: f32| {
                    let ux = bx + ox * p[2];
                    let mut uy = by + oy * p[3];
                    if flip {
                        uy = 1. - uy;
                    }
                    src.sample_level([ux, uy], 0.)
                };
                for y in 0..lim_y {
                    let gy = if flip { p[1] - 1. - y as f32 } else { y as f32 };
                    let by = p[3] * (gy + 0.5);
                    for x in 0..lim_x {
                        let bx = p[2] * (x as f32 + 0.5);
                        let dg = add4(add4(add4(tap(bx, by, 1., -1.), tap(bx, by, -1., -1.)), tap(bx, by, -1., 1.)), tap(bx, by, 1., 1.));
                        let ax1 = add4(add4(add4(tap(bx, by, -1., 0.), tap(bx, by, 0., -1.)), tap(bx, by, 1., 0.)), tap(bx, by, 0., 1.));
                        let ax2 = add4(add4(add4(tap(bx, by, -2., 0.), tap(bx, by, 0., -2.)), tap(bx, by, 2., 0.)), tap(bx, by, 0., 2.));
                        dst.store(x, y, diamond(tap(bx, by, 0., 0.), ax1, dg, ax2));
                    }
                }
            }
            14 => {
                let segments = resolve_storage(&step.bindings[0])?;
                let count = (segments[0] as usize).min((segments.len() / 4).saturating_sub(1));
                let pixel = segments[1];
                for y in 0..max_y {
                    let py = (y as f32 + 0.5) * pixel;
                    for x in 0..max_x {
                        let px = (x as f32 + 0.5) * pixel;
                        let mut best = 1e30_f32;
                        let mut winding = 0i32;
                        for i in 1..=count {
                            let base = i * 4;
                            let (sx, sy, sz, sw) = (segments[base], segments[base + 1], segments[base + 2], segments[base + 3]);
                            let (ex, ey) = (sz - sx, sw - sy);
                            let (wx, wy) = (px - sx, py - sy);
                            let t = saturate((wx * ex + wy * ey) / (ex * ex + ey * ey).max(1e-12));
                            let (qx, qy) = (wx - t * ex, wy - t * ey);
                            best = best.min(qx * qx + qy * qy);
                            let below = sy <= py;
                            if below == (sw > py) {
                                let side = ex * wy - ey * wx;
                                if below && side > 0. { winding += 1; }
                                if !below && side < 0. { winding -= 1; }
                            }
                        }
                        let d = best.sqrt();
                        dst.store(x, y, [if winding != 0 { -d } else { d }, 0., 0., 1.]);
                    }
                }
            }
            15 => {
                let p = resolve_uniform(&step.bindings[0])?;
                let in_a = ref_resolve_tex(&step.bindings[2], frame, textures, images)?;
                let (dx, dy) = (p[0] as i32, p[1] as i32);
                let sigma = p[2];
                let radius = (sigma * 3.).ceil() as i32;
                let weights: Vec<f32> = (-radius..=radius)
                    .map(|k| (-0.5 * (k * k) as f32 / (sigma * sigma)).exp())
                    .collect();
                let total: f32 = weights.iter().sum();
                for y in 0..max_y {
                    for x in 0..max_x {
                        let mut sum = 0.0f32;
                        for (idx, k) in (-radius..=radius).enumerate() {
                            let sx = (x as i32).wrapping_add(dx.wrapping_mul(k));
                            let sy = (y as i32).wrapping_add(dy.wrapping_mul(k));
                            sum += weights[idx] * half_round(in_a.load_clamped(sx, sy)[0]);
                        }
                        dst.store(x, y, [half_round(sum / total), 0., 0., 1.]);
                    }
                }
            }
            16 => {
                let p = resolve_uniform(&step.bindings[0])?;
                let in_a = ref_resolve_tex(&step.bindings[2], frame, textures, images)?;
                let in_b = ref_resolve_tex(&step.bindings[3], frame, textures, images)?;
                let (zero, one) = (p[0], p[1]);
                for y in 0..max_y {
                    let yi = y as i32;
                    for x in 0..max_x {
                        let xi = x as i32;
                        let n = unit([
                            in_b.load_clamped(xi + 1, yi)[0] - in_b.load_clamped(xi - 1, yi)[0],
                            in_b.load_clamped(xi, yi - 1)[0] - in_b.load_clamped(xi, yi + 1)[0],
                        ]);
                        let d = zero
                            + half_round(saturate((zero - in_a.load_clamped(xi, yi)[0]) / (zero - one)))
                                * (one - zero);
                        dst.store(x, y, [half_round(d), half_round(n[0]), half_round(n[1]), 1.]);
                    }
                }
            }
            17 => {
                let p = resolve_uniform(&step.bindings[0])?;
                let arg = [p[4], p[5], p[6], p[7]];
                let arg2 = [p[8], p[9], p[10]];
                for y in 0..max_y {
                    let qy = p[1] - (y as f32 + 0.5) * p[2];
                    for x in 0..max_x {
                        let qx = p[0] + (x as f32 + 0.5) * p[2];
                        let q = [qx, qy];
                        let r = ref_supercircle_sdf([qx.abs(), qy.abs()], [arg[0], arg[1]], arg2[2], [arg2[0], arg2[1]]);
                        let sg = signs(q);
                        let oval = unit([qx, arg[0] * qy / arg[1]]);
                        let n = unit(mix2([r[1] * sg[0], r[2] * sg[1]], oval, arg[3]));
                        dst.store(x, y, [half_round(r[0]), half_round(n[0]), half_round(n[1]), 1.]);
                    }
                }
            }
            18 => {
                let p = resolve_uniform(&step.bindings[0])?;
                for y in 0..max_y {
                    for x in 0..max_x {
                        dst.store(x, y, [p[0], 0., 0., 0.]);
                    }
                }
            }
            19 => {
                let p = resolve_uniform(&step.bindings[0])?;
                let in_a = ref_resolve_tex(&step.bindings[2], frame, textures, images)?;
                let in_b = ref_resolve_tex(&step.bindings[3], frame, textures, images)?;
                let (ox, oy) = (p[0] as i32, p[1] as i32);
                let (smooth, clamp) = (p[2], p[3]);
                let b_dims = in_b.dims();
                for y in 0..max_y {
                    let qy = (y as i32).wrapping_sub(oy);
                    for x in 0..max_x {
                        let qx = (x as i32).wrapping_sub(ox);
                        let mut a = in_a.load(x as i32, y as i32);
                        if qx >= 0 && qy >= 0 && qx < b_dims[0] as i32 && qy < b_dims[1] as i32 {
                            let e = in_b.load(qx, qy);
                            let db = e[0].min(clamp);
                            if a[3] <= 0. {
                                a = [db, e[1], e[2], 1.];
                            } else {
                                let k = smooth * saturate(0.5 - 0.5 * (a[1] * e[1] + a[2] * e[2]));
                                let h = if k > 0. {
                                    saturate(0.5 + 0.5 * (db - a[0]) / k)
                                } else if a[0] <= db {
                                    1.
                                } else {
                                    0.
                                };
                                let d = mix(db, a[0], h) - k * h * (1. - h);
                                let nx = mix(e[1], a[1], h);
                                let ny = mix(e[2], a[2], h);
                                a = [half_round(d), half_round(nx), half_round(ny), 1.];
                            }
                        }
                        dst.store(x, y, a);
                    }
                }
            }
            20 => {
                let in_a = ref_resolve_tex(&step.bindings[2], frame, textures, images)?;
                let a_dims = in_a.dims();
                for y in 0..max_y {
                    let ay = y as i32 - 1;
                    for x in 0..max_x {
                        let ax = x as i32 - 1;
                        let val = if ax >= 0 && ay >= 0 && ax < a_dims[0] as i32 && ay < a_dims[1] as i32 {
                            in_a.load(ax, ay)
                        } else {
                            [0.; 4]
                        };
                        dst.store(x, y, val);
                    }
                }
            }
            23 => {
                let p = resolve_uniform(&step.bindings[0])?;
                let mask = ref_resolve_tex(&step.bindings[2], frame, textures, images)?;
                for y in 0..max_y {
                    let yi = y as i32;
                    for x in 0..max_x {
                        let xi = x as i32;
                        let c = ref_flood_alpha(mask, xi, yi);
                        let low = ref_flood_alpha(mask, xi - 1, yi)
                            .min(ref_flood_alpha(mask, xi + 1, yi))
                            .min(ref_flood_alpha(mask, xi, yi - 1).min(ref_flood_alpha(mask, xi, yi + 1)));
                        let seed = if low <= p[0] && c > p[0] { [x as u32, y as u32] } else { [0, 0] };
                        dst.store(x, y, flood_pack(seed));
                    }
                }
            }
            24 => {
                let p = resolve_uniform(&step.bindings[0])?;
                let mask = ref_resolve_tex(&step.bindings[2], frame, textures, images)?;
                let seeds = ref_resolve_tex(&step.bindings[3], frame, textures, images)?;
                let jump = p[0] as i32;
                let thresh = p[1];
                for y in 0..max_y {
                    let yi = y as i32;
                    for x in 0..max_x {
                        let xi = x as i32;
                        let inside = ref_flood_alpha(mask, xi, yi) > thresh;
                        let mut best = 1e30_f32;
                        let mut found = false;
                        let mut seed = [x as u32, y as u32];
                        for i in -1i32..=1 {
                            for j in -1i32..=1 {
                                let s = ref_flood_seed(
                                    seeds,
                                    xi.wrapping_add(i.wrapping_mul(jump)),
                                    yi.wrapping_add(j.wrapping_mul(jump)),
                                );
                                if s[0] == 0 {
                                    continue;
                                }
                                let dx = xi as f32 - s[0] as f32;
                                let dy = yi as f32 - s[1] as f32;
                                let a = ref_flood_alpha(mask, s[0] as i32, s[1] as i32);
                                let cand = if inside { a } else { 1. - a } + (dx * dx + dy * dy).sqrt();
                                if cand < best {
                                    seed = s;
                                    best = half_round(cand.min(65504.));
                                    found = true;
                                }
                            }
                        }
                        if !found {
                            seed = [0, 0];
                        }
                        dst.store(x, y, flood_pack(seed));
                    }
                }
            }
            25 => {
                let p = resolve_uniform(&step.bindings[0])?;
                let mask = ref_resolve_tex(&step.bindings[2], frame, textures, images)?;
                let seeds = ref_resolve_tex(&step.bindings[3], frame, textures, images)?;
                for y in 0..max_y {
                    let yi = y as i32;
                    for x in 0..max_x {
                        let xi = x as i32;
                        let s = ref_flood_seed(seeds, xi, yi);
                        let inside = p[0] < ref_flood_alpha(mask, xi, yi);
                        let dx = xi as f32 - s[0] as f32;
                        let dy = yi as f32 - s[1] as f32;
                        let big_l = (dx * dx + dy * dy).sqrt();
                        let d = (if inside { -big_l } else { big_l }
                            + 0.5
                            - ref_flood_alpha(mask, s[0] as i32, s[1] as i32))
                            * p[1];
                        dst.store(x, y, [half_round(d), 0., 0., 1.]);
                    }
                }
            }
            _ => return None,
        }
        match step.target {
            Target::Texture(i, mip) => *textures.get_mut(i)?.mips.get_mut(mip as usize)? = dst,
            Target::Image => *image_out?.mips.first_mut()? = dst,
            Target::Frame => return None,
        }
        Some(())
    }

    fn ref_sample_glass(u: &[f32], tex: RefTex<'_>, uv: [f32; 2], l: f32) -> [f32; 4] {
        let (to_lin, _) = srgb_powers();
        lin4p_with(linear_light(u), to_lin, tex.sample_level(uv, l))
    }

    fn ref_tap4(u: &[f32], tex: RefTex<'_>, p: [f32; 2], o: [f32; 2], l: f32) -> [f32; 4] {
        if o[0] == 0. && o[1] == 0. {
            return ref_sample_glass(u, tex, p, l);
        }
        let a = ref_sample_glass(u, tex, [p[0] + o[0], p[1] + o[1]], l);
        let b = ref_sample_glass(u, tex, [p[0] + o[0], p[1] - o[1]], l);
        let c = ref_sample_glass(u, tex, [p[0] - o[0], p[1] + o[1]], l);
        let d = ref_sample_glass(u, tex, [p[0] - o[0], p[1] - o[1]], l);
        scale4(add4(add4(add4(b, a), c), d), 0.25)
    }

    fn ref_aberrate(u: &[f32], tex: RefTex<'_>, uv: [f32; 2], off: [f32; 2], r: f32, texel4: [f32; 2]) -> [f32; 4] {
        let l = lod(r);
        let o = [l * texel4[0], l * texel4[1]];
        if off[0] == 0. && off[1] == 0. {
            let s = ref_tap4(u, tex, uv, o, l);
            let denom = s[3].max(EPS);
            let qr = if s[0].abs() < EPS { 0. } else { s[0] } / denom;
            let qg = if s[1].abs() < EPS { 0. } else { s[1] } / denom;
            let qb = if s[2].abs() < EPS { 0. } else { s[2] } / denom;
            let a = (s[3] * 7.) * 0.14285715;
            let rgb = [qr, qg * 0.999_755_86, qb];
            return [rgb[0] * a, rgb[1] * a, rgb[2], a * a];
        }
        let mut acc = [0.0f32; 4];
        let mut w = 1.0f32;
        for _ in 0..3 {
            let s = ref_tap4(u, tex, [w * off[0] + uv[0], w * off[1] + uv[1]], o, l);
            let denom = s[3].max(EPS);
            let q0 = if s[0].abs() < EPS { 0. } else { s[0] } / denom;
            let q1 = if s[1].abs() < EPS { 0. } else { s[1] } / denom;
            acc[0] += w * q0;
            acc[1] += (1. - w) * q1;
            acc[3] += s[3];
            w -= 0.33333334;
        }
        w = 0.0;
        for _ in 0..4 {
            let s = ref_tap4(u, tex, [uv[0] - w * off[0], uv[1] - w * off[1]], o, l);
            let denom = s[3].max(EPS);
            let q0 = if s[1].abs() < EPS { 0. } else { s[1] } / denom;
            let q1 = if s[2].abs() < EPS { 0. } else { s[2] } / denom;
            acc[1] += (1. - w) * q0;
            acc[2] += w * q1;
            acc[3] += s[3];
            w += 0.33333334;
        }
        let a = acc[3] * 0.14285715;
        let rgb = [acc[0] * 0.5, acc[1] * 0.333_251_95, acc[2] * 0.5];
        [rgb[0] * a, rgb[1] * a, rgb[2], a * a]
    }

    fn ref_covered(sdf: RefTex<'_>, q: [f32; 4], pt: [f32; 2]) -> bool {
        let dims = sdf.dims();
        let px = [q[2] / dims[0] as f32, q[3] / dims[1] as f32];
        pt[0] >= q[0] + px[0]
            && pt[1] >= q[1] + px[1]
            && pt[0] < q[0] + q[2] - px[0]
            && pt[1] < q[1] + q[3] - px[1]
    }

    fn ref_scene_sdf_tex(u: &[f32], sdf: RefTex<'_>, q: [f32; 4], point: [f32; 2], rounded: bool) -> [f32; 4] {
        if sdf.dims()[0] > 1 {
            let uv = [(point[0] - q[0]) / q[2], 1. - (point[1] - q[1]) / q[3]];
            return sdf.sample_level(uv, 0.);
        }
        let dummy = TextureBuf { mips: vec![Mip::new(1, 1, Format::Rgba16F)] };
        ref_scene_sdf(u, TexRef::Texture(&dummy), q, point, rounded)
    }

    fn ref_glass_pixel(u: &[f32], tex: RefTex<'_>, sdf: RefTex<'_>, q: [f32; 4], pt: [f32; 2], s: [f32; 4], fw: f32) -> [f32; 4] {
        if sdf.dims()[0] > 1 && !ref_covered(sdf, q, pt) {
            return [0.; 4];
        }
        let has_c = u[ul::FLAG_C] > 0.5;
        let has_r = u[ul::FLAG_R] > 0.5;
        let has_e = u[ul::FLAG_E] > 0.5;
        let dims = tex.dims();
        let size = [dims[0] as f32, dims[1] as f32];
        let uv = [
            (pt[0] - u[ul::CAPTURE_ORIGIN]) * u[ul::POINTS_TO_TEXELS] / size[0],
            (pt[1] - u[ul::CAPTURE_ORIGIN + 1]) * u[ul::POINTS_TO_TEXELS] / size[1],
        ];
        let d = s[0];
        let n = [s[1], s[2]];
        let alpha = s[3] * saturate(-d / fw + 0.5);
        let outside = alpha < 1.;
        let sh2 = if outside {
            ref_scene_sdf_tex(u, sdf, q, [pt[0] + u[ul::SHADOW_OFFSET], pt[1] + u[ul::SHADOW_OFFSET + 1]], true)
        } else {
            [0.; 4]
        };
        let ring_op = if has_c { u[ul::RING_SHADOW_OPACITY] } else { 0. };
        let ring_mask = u[ul::RING_SHADOW_MASK];
        let dm = u4(u, ul::DISPLACEMENT_MAT);
        let mut big_n = [dot2(n, [dm[0], dm[1]]), dot2(n, [dm[2], dm[3]])];
        if u[ul::SHAPE_XFORM + 2] > 0. {
            big_n[0] *= u[ul::SHAPE_XFORM + 2];
            big_n[1] *= u[ul::SHAPE_XFORM + 3];
        }
        let stroke = u[ul::STROKE_MODE] > 0.5;
        let mut hl = 0.0f32;
        let kh = u[ul::KEY_FILL_HIGHLIGHT_HEIGHT];
        if has_c && kh > 0. {
            let eo = u[ul::KEY_FILL_HIGHLIGHT_EFFECT_OFFSET] + d;
            let neo = -eo;
            let hw = fw * 0.5;
            let skip = (eo >= hw) || if stroke { alpha >= 1. } else { kh + hw <= neo };
            if !skip {
                let ifw = 1. / fw;
                let (f, gate) = if stroke {
                    (1., 1. - alpha)
                } else {
                    let t = 1. - saturate(neo / kh);
                    (mix(if t != 0. { 1. } else { 0. }, t, 0.75), saturate((eo + kh) * ifw + 0.5))
                };
                let m = (f * gate) * saturate(neo * ifw + 0.5);
                let sp = u[ul::KEY_FILL_HIGHLIGHT_SPREAD];
                let isp = 1. / (1. - sp).max(EPS);
                let dd = dot2(u2(u, ul::KEY_FILL_HIGHLIGHT_DIR), n);
                let amt = u[ul::KEY_FILL_HIGHLIGHT_AMOUNT];
                let kx = saturate((dd - sp) * isp) * m;
                let ky = saturate((-dd - sp) * isp) * m;
                hl = kx / (amt * (1. - kx) + 1.).max(EPS) + ky / (amt * (1. - ky) + 1.).max(EPS);
            }
        }
        let mut ring = 0.0f32;
        if ring_op > 0. && (alpha > 0. || ring_mask < 1.) {
            let rs = ref_scene_sdf_tex(u, sdf, q, [pt[0] + u[ul::RING_SHADOW_OFFSET], pt[1] + u[ul::RING_SHADOW_OFFSET + 1]], true);
            let ir = 1. / u[ul::RING_SHADOW_RADIUS].max(EPS);
            let a = ir * rs[0];
            let b = a + u[ul::RING_SHADOW_STROKE_WIDTH] * ir;
            let g = saturate(gauss_cdf(a, 0.176_757_81) - gauss_cdf(b, 0.176_757_81));
            ring = ((ring_op * rs[3]) * g) * mix(1., alpha, ring_mask);
        }
        let mut shadow = [0.0f32; 4];
        if outside {
            let sh = (gauss_cdf(u[ul::SHADOW_INV_RADIUS] * sh2[0], 0.25) * sh2[3]) * u[ul::SHADOW_OPACITY];
            if alpha == 0. && sh < EPS && hl < EPS && ring < EPS {
                return [0.; 4];
            }
            let k = u[ul::SHADOW_CONTRIBUTION];
            let sb = bias(u, ul::SHADOW_CM0);
            let mut sc = [sb[0], sb[1], sb[2], u[ul::SHADOW_FACE_OPACITY]];
            if has_e && k > EPS {
                let off = bevel(u[ul::SHADOW_AMOUNT], u[ul::SHADOW_INV_HEIGHT], -(u[ul::SHADOW_DIST_OFFSET] + d));
                let x = unpremul(ref_sample_glass(u, tex, [off * big_n[0] + uv[0], off * big_n[1] + uv[1]], lod(u[ul::SHADOW_BLUR_RADIUS])));
                let r = rows(u, ul::SHADOW_CM0, x);
                sc = [r[0] * k + sb[0], r[1] * k + sb[1], r[2] * k + sb[2], mix(u[ul::SHADOW_FACE_OPACITY], 1., k)];
            }
            shadow = scale4(sc, sh);
        }
        let mut body = [0.0f32; 4];
        if alpha > 0. {
            let negd = -d;
            let mut r = u[ul::BLUR_ALPHA0] * u[ul::BLUR_RADIUS];
            let mut uv_i = uv;
            if has_r {
                let off = bevel(u[ul::INNER_REFRACTION_AMOUNT], u[ul::INNER_REFRACTION_INV_HEIGHT], negd);
                r = blur_radius(u, off + d);
                if has_e {
                    let qx = half_round(off * big_n[0] + uv[0]);
                    let qy = half_round(off * -big_n[1] + (1. - uv[1]));
                    uv_i = [qx, 1. - qy];
                } else {
                    uv_i = [off * big_n[0] + uv[0], off * big_n[1] + uv[1]];
                }
            }
            let aberr = u[ul::ABERRATION_AMOUNT];
            let c0 = if has_r && has_e && aberr != 0. {
                let a = u2(u, ul::ABERRATION_DIR);
                let r1 = [dot2([dm[0], dm[1]], a), a[0] * dm[1] - a[1] * dm[0]];
                let r2 = [dot2([dm[2], dm[3]], a), a[0] * dm[3] - a[1] * dm[2]];
                let ds = disp_scale(u);
                let big_v = [dot2(r2, n) * ds[1], dot2(r1, n) * ds[0]];
                let off_a = bevel(aberr, u[ul::INV_ABERRATION_HEIGHT], negd - u[ul::ABERRATION_OFFSET]);
                ref_aberrate(u, tex, uv_i, [off_a * big_v[0], off_a * big_v[1]], r, [0.25 / size[0], 0.25 / size[1]])
            } else {
                let s0 = ref_sample_glass(u, tex, uv_i, lod(r));
                let f = flush3([s0[0], s0[1], s0[2]]);
                [f[0], f[1], f[2], s0[3]]
            };
            let denom = c0[3].max(EPS);
            let base = [c0[0] / denom, c0[1] / denom, c0[2] / denom];
            let mut c = [base[0], base[1], base[2], 1.];
            if has_c && u[ul::BLUR_FILL_ENABLED] > 0.5 {
                let l = lod(u[ul::BLUR_FILL_BLUR_RADIUS]);
                let ox = (l * 0.25) / size[0];
                let oy = -((l * 0.25) / size[1]);
                let fb = unpremul(scale4(
                    add4(
                        ref_sample_glass(u, tex, [uv[0] - ox, uv[1] - oy], l),
                        ref_sample_glass(u, tex, [uv[0] + ox, uv[1] + oy], l),
                    ),
                    0.5,
                ));
                let dk = u[ul::BLUR_FILL_DARKEN_OPACITY];
                let lt = u[ul::BLUR_FILL_LIGHTEN_OPACITY];
                let no = u[ul::BLUR_FILL_NORMAL_OPACITY];
                let rem = 1. - (dk + lt);
                let t = [
                    lt * base[0].max(fb[0]) + dk * base[0].min(fb[0]) + rem * base[0],
                    lt * base[1].max(fb[1]) + dk * base[1].min(fb[1]) + rem * base[1],
                    lt * base[2].max(fb[2]) + dk * base[2].min(fb[2]) + rem * base[2],
                ];
                let m = mix3(t, fb, no);
                c = [m[0], m[1], m[2], 1.];
            }
            let refr_op = u[ul::REFRACTION_OPACITY];
            if has_r && refr_op > 0. {
                let t = ramp(d, u[ul::REFRACTION_THRESHOLD0], u[ul::REFRACTION_THRESHOLD1]);
                if t > 0. {
                    let off = bevel(u[ul::OUTER_REFRACTION_AMOUNT], u[ul::OUTER_REFRACTION_INV_HEIGHT], negd);
                    let rr = ref_sample_glass(u, tex, [off * big_n[0] + uv[0], off * big_n[1] + uv[1]], lod(blur_radius(u, off + d)));
                    let rf = flush3([rr[0], rr[1], rr[2]]);
                    c = mix4(c, [rf[0], rf[1], rf[2], rr[3]], refr_op * t);
                }
            }
            let face_op = u[ul::FACE_OPACITY];
            if face_op > 0. {
                let fm = face_matrix(u, [c[0], c[1], c[2]]);
                let m = mix3([c[0], c[1], c[2]], fm, face_op);
                c = [m[0], m[1], m[2], c[3]];
            }
            if has_e {
                let t = ramp(d, u[ul::EDGE_BLEED_DIST0], u[ul::EDGE_BLEED_DIST1]);
                let bleed_op = u[ul::EDGE_BLEED_OPACITY];
                if t > 0. && bleed_op != 0. {
                    let off = bevel(u[ul::EDGE_BLEED_AMOUNT], u[ul::EDGE_BLEED_INV_HEIGHT], negd);
                    let bb = unpremul(ref_sample_glass(u, tex, [off * big_n[0] + uv[0], off * big_n[1] + uv[1]], lod(u[ul::EDGE_BLEED_BLUR_RADIUS])));
                    let br = rows(u, ul::BLEED_CM0, bb);
                    let bbias = bias(u, ul::BLEED_CM0);
                    let bc = [br[0] + bbias[0], br[1] + bbias[1], br[2] + bbias[2]];
                    let luma = saturate(dot3([c[0], c[1], c[2]], [0.2125, 0.7154, 0.0721]));
                    let bd = u2(u, ul::BLEED_DARKEN);
                    let mut k = bd[0] * luma + bd[1];
                    k = (k * k) * t;
                    let m = mix3([c[0], c[1], c[2]], bc, (k * k) * bleed_op);
                    c = [m[0], m[1], m[2], c[3]];
                }
            }
            body = c;
        }
        let mut col = mix4(shadow, body, alpha);
        col = [col[0] * (1. - ring), col[1] * (1. - ring), col[2] * (1. - ring), col[3] * (1. - ring) + ring];
        if hl > EPS {
            let a = col[3];
            let mut rgb = [col[0], col[1], col[2]];
            let mut src = [0.; 3];
            if a < 1. {
                src = unpremul(ref_sample_glass(u, tex, uv, 0.));
                let mut sp = src;
                let face_op = u[ul::FACE_OPACITY];
                if face_op > 0. {
                    let mut f = face_matrix(u, src);
                    if u[ul::WANTS_HIGHLIGHT_BIAS_CORRECTION] > 0.5 {
                        let neg = u[ul::KEY_FILL_HIGHLIGHT_COLOR_BIAS] < 0.;
                        for c in 0..3 {
                            f[c] = if neg { f[c].min(src[c]) } else { f[c].max(src[c]) };
                        }
                    }
                    sp = mix3(src, f, face_op * hl);
                }
                for c in 0..3 {
                    rgb[c] += sp[c] * (1. - a);
                }
            }
            let b = u[ul::KEY_FILL_HIGHLIGHT_COLOR_BIAS] * hl;
            let cc = [(b * (-2. * rgb[0] + 3.) + 1.) * rgb[0], (b * (-2. * rgb[1] + 3.) + 1.) * rgb[1], (b * (-2. * rgb[2] + 3.) + 1.) * rgb[2]];
            let na = (1. - a) * (u[ul::HIGHLIGHT_EXTENSION] * hl) + a;
            col = [cc[0] - (1. - na) * src[0], cc[1] - (1. - na) * src[1], cc[2] - (1. - na) * src[2], na];
        }
        let hold = u[ul::HOLDING_TONE_OPACITY];
        if hold > 0. {
            let t = 1. - saturate((d - u[ul::SDR_SHADOW_DIST0]) * u[ul::SDR_SHADOW_INV]);
            let sa = saturate(col[3]);
            let denom = col[3].max(EPS);
            let sw = u[ul::SDR_WHITE_VALUE];
            col = mix4(col, [sw * col[0] * sa / denom, sw * col[1] * sa / denom, sw * col[2] * sa / denom, sa], t * hold);
        }
        let cl = u[ul::CLAMP_LIMIT];
        if cl > 0. {
            let denom = col[3].max(EPS);
            let mut x = [col[0] / denom, col[1] / denom, col[2] / denom];
            if u[ul::PRESERVE_HUE] > 0.5 {
                let m = x[0].max(x[1]).max(x[2]);
                if m > cl {
                    let s = cl / m;
                    x = [x[0] * s, x[1] * s, x[2] * s];
                }
            } else {
                x = [x[0].clamp(-0.75, cl), x[1].clamp(-0.75, cl), x[2].clamp(-0.75, cl)];
            }
            col = [x[0] * col[3], x[1] * col[3], x[2] * col[3], col[3]];
        }
        let edr = u[ul::EDR_SCALE];
        let (_, to_enc) = srgb_powers();
        enc4p_with(linear_light(u), to_enc, [edr * col[0], edr * col[1], edr * col[2], col[3]])
    }

    fn ref_run_draw(
        step: &Step,
        frame: &mut RefFrame,
        textures: &mut [TextureBuf],
        images: &[TextureBuf],
    ) -> Option<()> {
        let StepKind::Draw { blend, area } = step.kind else {
            return None;
        };
        let target_dims = match step.target {
            Target::Frame => frame.full,
            Target::Texture(i, mip) => {
                let m = textures.get(i)?.mips.get(mip as usize)?;
                [m.width, m.height]
            }
            Target::Image => return None,
        };
        let [x0, y0, x1, y1] = draw_rect(area, target_dims);
        if x1 <= x0 || y1 <= y0 {
            return Some(());
        }
        let (rw, rh) = ((x1 - x0) as usize, (y1 - y0) as usize);
        let mut staged = vec![[0.0f32; 4]; rw * rh];
        let (to_lin, to_enc) = srgb_powers();
        match step.entry {
            1 => {
                let tex = ref_resolve_tex(&step.bindings[0], Some(frame), textures, images)?;
                let u = resolve_uniform(&step.bindings[2])?;
                let sdf = ref_resolve_tex(&step.bindings[4], Some(frame), textures, images)?;
                let q = u4(resolve_uniform(&step.bindings[5])?, 0);
                let inv_scale = 1. / u[ul::DEVICE_SCALE];
                let (ox, oy) = (u[ul::ORIGIN_PX], u[ul::ORIGIN_PX + 1]);
                let eval_pt = |px: i32, py: i32| [(px as f32 + 0.5 + ox) * inv_scale, (py as f32 + 0.5 + oy) * inv_scale];
                let mut qy = y0 & !1;
                while qy < y1 {
                    let mut qx = x0 & !1;
                    while qx < x1 {
                        let pts = [eval_pt(qx, qy), eval_pt(qx + 1, qy), eval_pt(qx, qy + 1), eval_pt(qx + 1, qy + 1)];
                        let ss = pts.map(|pt| ref_scene_sdf_tex(u, sdf, q, pt, false));
                        let fw = quad_fwidth(ss.map(|s| s[0]), EPS);
                        for (idx, (dx, dy)) in [(0, 0), (1, 0), (0, 1), (1, 1)].into_iter().enumerate() {
                            let (px, py) = (qx + dx, qy + dy);
                            if px >= x0 && px < x1 && py >= y0 && py < y1 {
                                staged[(py - y0) as usize * rw + (px - x0) as usize] =
                                    ref_glass_pixel(u, tex, sdf, q, pts[idx], ss[idx], fw[idx]);
                            }
                        }
                        qx += 2;
                    }
                    qy += 2;
                }
            }
            2 => {
                let tex = ref_resolve_tex(&step.bindings[0], Some(frame), textures, images)?;
                let u = resolve_uniform(&step.bindings[2])?;
                let v = resolve_uniform(&step.bindings[3])?;
                let sdf = ref_resolve_tex(&step.bindings[4], Some(frame), textures, images)?;
                let q = u4(resolve_uniform(&step.bindings[5])?, 0);
                let inv_scale = 1. / u[ul::DEVICE_SCALE];
                let (ox, oy) = (u[ul::ORIGIN_PX], u[ul::ORIGIN_PX + 1]);
                let is_tex = sdf.dims()[0] > 1;
                let eval_pt = |px: i32, py: i32| [(px as f32 + 0.5 + ox) * inv_scale, (py as f32 + 0.5 + oy) * inv_scale];
                let mut qy = y0 & !1;
                while qy < y1 {
                    let mut qx = x0 & !1;
                    while qx < x1 {
                        let pts = [eval_pt(qx, qy), eval_pt(qx + 1, qy), eval_pt(qx, qy + 1), eval_pt(qx + 1, qy + 1)];
                        let d = pts.map(|pt| ref_scene_sdf_tex(u, sdf, q, pt, false)[0]);
                        let fw = quad_fwidth(d, 0.0001);
                        for (idx, (dx, dy)) in [(0, 0), (1, 0), (0, 1), (1, 1)].into_iter().enumerate() {
                            let (px, py) = (qx + dx, qy + dy);
                            if px >= x0 && px < x1 && py >= y0 && py < y1 {
                                let b = tex.load(px, py);
                                staged[(py - y0) as usize * rw + (px - x0) as usize] =
                                    if is_tex && !ref_covered(sdf, q, pts[idx]) { b } else { tint_pixel(v, b, d[idx], fw[idx]) };
                            }
                        }
                        qx += 2;
                    }
                    qy += 2;
                }
            }
            3 => {
                let tex = ref_resolve_tex(&step.bindings[0], Some(frame), textures, images)?;
                let u = resolve_uniform(&step.bindings[2])?;
                let v = resolve_uniform(&step.bindings[3])?;
                let sdf = ref_resolve_tex(&step.bindings[4], Some(frame), textures, images)?;
                let q = u4(resolve_uniform(&step.bindings[5])?, 0);
                let inv_scale = 1. / u[ul::DEVICE_SCALE];
                let (ox, oy) = (u[ul::ORIGIN_PX], u[ul::ORIGIN_PX + 1]);
                let is_tex = sdf.dims()[0] > 1;
                let lin = linear_light(u);
                let eval_pt = |px: i32, py: i32| [(px as f32 + 0.5 + ox) * inv_scale, (py as f32 + 0.5 + oy) * inv_scale];
                let mut qy = y0 & !1;
                while qy < y1 {
                    let mut qx = x0 & !1;
                    while qx < x1 {
                        let pts = [eval_pt(qx, qy), eval_pt(qx + 1, qy), eval_pt(qx, qy + 1), eval_pt(qx + 1, qy + 1)];
                        let ss = pts.map(|pt| ref_scene_sdf_tex(u, sdf, q, pt, false));
                        let big_d = ss.map(|s| {
                            let il = 1. / (s[1] * s[1] + s[2] * s[2]).max(1e-12).sqrt();
                            let d0 = -(v[33] + s[0]);
                            if v[40] != 0. { il * d0 } else { d0 }
                        });
                        let fw = quad_fwidth(big_d, 0.0001);
                        for (idx, (dx, dy)) in [(0, 0), (1, 0), (0, 1), (1, 1)].into_iter().enumerate() {
                            let (px, py) = (qx + dx, qy + dy);
                            if px >= x0 && px < x1 && py >= y0 && py < y1 {
                                let b0 = tex.load(px, py);
                                staged[(py - y0) as usize * rw + (px - x0) as usize] =
                                    if is_tex && !ref_covered(sdf, q, pts[idx]) { b0 } else { rim_pixel_fast(lin, (to_lin, to_enc), v, b0, ss[idx], big_d[idx], fw[idx]) };
                            }
                        }
                        qx += 2;
                    }
                    qy += 2;
                }
            }
            4 => {
                let tex = ref_resolve_tex(&step.bindings[0], Some(frame), textures, images)?;
                let u = resolve_uniform(&step.bindings[2])?;
                let p = resolve_uniform(&step.bindings[6])?;
                let aux = ref_resolve_tex(&step.bindings[7], Some(frame), textures, images)?;
                let noise = ref_resolve_tex(&step.bindings[8], Some(frame), textures, images)?;
                let lin = linear_light(u);
                let off = p[69] > 0.5;
                for py in y0..y1 {
                    for px in x0..x1 {
                        let fpx = px as f32 + 0.5 + p[80];
                        let fpy = py as f32 + 0.5 + p[81];
                        let dst = lin4p_with(lin, to_lin, tex.load(fpx as i32, fpy as i32));
                        let root = [fpx + p[76], fpy + p[77]];
                        let pt = [root[0] / p[22], root[1] / p[22]];
                        let mut cov = p[21];
                        let mut clipped = 1.0f32;
                        if p[29] > 0.5 { cov *= stretched_coverage(p, pt, [p[24], p[25], p[26], p[27]], p[28]); }
                        if p[36] > 0.5 { cov *= aux.sample_level([(pt[0] - p[32]) / p[34], (pt[1] - p[33]) / p[35]], 0.)[0]; }
                        if p[45] > 0.5 { clipped = stretched_coverage(p, pt, [p[40], p[41], p[42], p[43]], p[44]); }
                        if !off { cov *= clipped; }
                        if p[53] > 0.5 { cov *= 1. - squircle_coverage(pt, [p[48], p[49], p[50], p[51]], p[52], p[22]); }
                        if p[56] > 0.5 {
                            let centre = [p[57], p[58]];
                            if p[70] > 0. {
                                let rt = p[59] / p[70];
                                let sigma = 0.9153 * rt + 0.1518;
                                let k = 1. / (sigma * std::f32::consts::SQRT_2);
                                let reach = 3.05 * sigma;
                                let uv = [(pt[0] - (centre[0] - p[59])) / p[70] - 0.5, (pt[1] - (centre[1] - p[59])) / p[70] - 0.5];
                                let i0 = [uv[0].floor(), uv[1].floor()];
                                let fr = [uv[0] - i0[0], uv[1] - i0[1]];
                                let tt = [i0[0] + 0.5, i0[0] + 1.5, i0[1] + 0.5, i0[1] + 1.5];
                                let mut f = [0.0f32; 4];
                                for q in 0..4 {
                                    let t = tt[q];
                                    if !(t + reach < 0. || t - 2. * rt > reach) {
                                        f[q] = 0.5 * (erf_approx(t.min(reach) * k) - erf_approx((t - 2. * rt).max(-reach) * k));
                                    }
                                }
                                let big_a = 0.7783 * 255.;
                                let (mut t00, mut t10, mut t01, mut t11) = (
                                    (big_a * f[0] * f[2]).round(),
                                    (big_a * f[1] * f[2]).round(),
                                    (big_a * f[0] * f[3]).round(),
                                    (big_a * f[1] * f[3]).round(),
                                );
                                if p[73] > 0.5 {
                                    let texel = |i: i32, j: i32| {
                                        let at_x = i.wrapping_add(p[82] as i32);
                                        let at_y = (p[83] as i32).wrapping_sub(j);
                                        let dims = aux.dims();
                                        if at_x < 0 || at_y < 0 || at_x >= dims[0] as i32 || at_y >= dims[1] as i32 {
                                            0.
                                        } else {
                                            (aux.load(at_x, at_y)[0] * 255.).round()
                                        }
                                    };
                                    let (ix, iy) = (i0[0] as i32, i0[1] as i32);
                                    t00 = texel(ix, iy);
                                    t10 = texel(ix.wrapping_add(1), iy);
                                    t01 = texel(ix, iy.wrapping_add(1));
                                    t11 = texel(ix.wrapping_add(1), iy.wrapping_add(1));
                                }
                                cov *= mix(mix(t00, t10, fr[0]), mix(t01, t11, fr[0]), fr[1]) / 255.;
                            } else {
                                let mut sh = p[61] * control_box_shadow(pt, centre, p[59], p[60]);
                                if off { sh = (sh * 255.).round() / 255.; }
                                cov *= sh;
                            }
                        }
                        let res = if cov <= 0. || clipped <= 0. {
                            if p[47] > 1.5 { [0.; 4] } else { dst }
                        } else {
                            let mut dither = false;
                            let mut amount = 0.0f32;
                            if p[63] > 0.5 {
                                let rpx = root[0].floor();
                                let up = p[68] - 1. - root[1].floor();
                                if rpx >= p[64] && rpx < p[66] && up >= p[65] && up < p[67] {
                                    let ax = ((rpx - p[64]) as u32 & 31) as i32;
                                    let ay = ((up - p[65]) as u32 & 31) as i32;
                                    amount = (noise.load(ax, ay)[0] * 255.).round() / 255. - 0.5;
                                    dither = true;
                                }
                            }
                            if off {
                                let mut a = cov;
                                if dither && a > 0. && a < 1. { a = saturate(a + amount * p[71]); }
                                let source = vibrant_source(p, a, dst, p[20]);
                                if p[69] > 1.5 {
                                    mix4(dst, over4(dst, source), clipped)
                                } else {
                                    let c = scale4(quantize4(source), clipped);
                                    if p[47] > 1.5 { c } else { over4(dst, c) }
                                }
                            } else {
                                let source = vibrant_source(p, cov, dst, p[20]);
                                let c = if p[62] > 0.5 { quantize4(source) } else { source };
                                over4(dst, c)
                            }
                        };
                        staged[(py - y0) as usize * rw + (px - x0) as usize] = enc4p_with(lin, to_enc, res);
                    }
                }
            }
            5 | 6 => {
                let tex = ref_resolve_tex(&step.bindings[0], Some(frame), textures, images)?;
                let p = resolve_uniform(&step.bindings[6])?;
                let aux = ref_resolve_tex(&step.bindings[7], Some(frame), textures, images)?;
                let adims = aux.dims();
                for py in y0..y1 {
                    for px in x0..x1 {
                        let fpx = px as f32 + 0.5 + p[80];
                        let fpy = py as f32 + 0.5 + p[81];
                        let ax = (fpx - p[78]) as i32;
                        let ay = (fpy - p[79]) as i32;
                        let a_val = if ax >= 0 && ay >= 0 && ax < adims[0] as i32 && ay < adims[1] as i32 { aux.load(ax, ay) } else { [0.; 4] };
                        let c = scale4(a_val, p[0]);
                        staged[(py - y0) as usize * rw + (px - x0) as usize] =
                            if step.entry == 5 { over4(tex.load(fpx as i32, fpy as i32), c) } else { c };
                    }
                }
            }
            7 => {
                let tex = ref_resolve_tex(&step.bindings[0], Some(frame), textures, images)?;
                let u = resolve_uniform(&step.bindings[2])?;
                let sdf = ref_resolve_tex(&step.bindings[4], Some(frame), textures, images)?;
                let q = u4(resolve_uniform(&step.bindings[5])?, 0);
                let p = resolve_uniform(&step.bindings[6])?;
                let inv_scale = 1. / u[ul::DEVICE_SCALE];
                let (ox, oy) = (u[ul::ORIGIN_PX] + p[80], u[ul::ORIGIN_PX + 1] + p[81]);
                let eval_pt = |px: i32, py: i32| [(px as f32 + 0.5 + ox) * inv_scale, (py as f32 + 0.5 + oy) * inv_scale];
                let mut qy = y0 & !1;
                while qy < y1 {
                    let mut qx = x0 & !1;
                    while qx < x1 {
                        let pts = [eval_pt(qx, qy), eval_pt(qx + 1, qy), eval_pt(qx, qy + 1), eval_pt(qx + 1, qy + 1)];
                        let d = pts.map(|pt| ref_scene_sdf_tex(u, sdf, q, pt, false)[0]);
                        let fw = quad_fwidth(d, 0.0001);
                        for (idx, (dx, dy)) in [(0, 0), (1, 0), (0, 1), (1, 1)].into_iter().enumerate() {
                            let (px, py) = (qx + dx, qy + dy);
                            if px >= x0 && px < x1 && py >= y0 && py < y1 {
                                let cov = saturate(0.5 - d[idx] / fw[idx]);
                                staged[(py - y0) as usize * rw + (px - x0) as usize] =
                                    scale4(tex.load((px as f32 + 0.5 + p[80]) as i32, (py as f32 + 0.5 + p[81]) as i32), cov);
                            }
                        }
                        qx += 2;
                    }
                    qy += 2;
                }
            }
            8 => {
                let tex = ref_resolve_tex(&step.bindings[0], Some(frame), textures, images)?;
                let u = resolve_uniform(&step.bindings[2])?;
                let sdf = ref_resolve_tex(&step.bindings[4], Some(frame), textures, images)?;
                let q = u4(resolve_uniform(&step.bindings[5])?, 0);
                let p = resolve_uniform(&step.bindings[6])?;
                let aux = ref_resolve_tex(&step.bindings[7], Some(frame), textures, images)?;
                let tdims = tex.dims();
                let adims = aux.dims();
                let ds = disp_scale(u);
                let inv_k = 1. / (p[22] * p[6]);
                let eval_pt = |px: i32, py: i32| [(px as f32 + 0.5 + p[80] + p[76]) * inv_k, (py as f32 + 0.5 + p[81] + p[77]) * inv_k];
                let mut qy = y0 & !1;
                while qy < y1 {
                    let mut qx = x0 & !1;
                    while qx < x1 {
                        let pts = [eval_pt(qx, qy), eval_pt(qx + 1, qy), eval_pt(qx, qy + 1), eval_pt(qx + 1, qy + 1)];
                        let ss = pts.map(|pt| ref_scene_sdf_tex(u, sdf, q, pt, false));
                        let e = ss.map(|s| -s[0]);
                        let fw = quad_fwidth(e, 0.0001);
                        for (idx, (dx, dy)) in [(0, 0), (1, 0), (0, 1), (1, 1)].into_iter().enumerate() {
                            let (px, py) = (qx + dx, qy + dy);
                            if px < x0 || px >= x1 || py < y0 || py >= y1 { continue; }
                            let fpx = px as f32 + 0.5 + p[80];
                            let fpy = py as f32 + 0.5 + p[81];
                            let whole = [fpx + p[76], fpy + p[77]];
                            let dst = scale4(tex.load(fpx as i32, fpy as i32), 1. - p[8]);
                            let out = if !(whole[0] >= p[0] && whole[0] < p[2] && whole[1] >= p[1] && whole[1] < p[3]) {
                                dst
                            } else {
                                let s = ss[idx];
                                let ei = e[idx];
                                let fwi = fw[idx];
                                let cov = if ei < -5. { 0. } else { saturate(ei / fwi + 0.5) * s[3] };
                                if cov < 0.003921569 {
                                    dst
                                } else {
                                    let height = p[4];
                                    let h = saturate(ei / height);
                                    let m = (1. - (1. - h) * (1. - h)).sqrt();
                                    let gate = saturate((height - ei) / fwi + 0.5);
                                    let vx = (1. - m) * s[1] * gate * ds[0];
                                    let vy = (1. - m) * s[2] * gate * ds[1];
                                    let mut bend = [p[5] * vx, p[5] * vy];
                                    let ax = (fpx - p[78]) as i32;
                                    let ay = (fpy - p[79]) as i32;
                                    let aux_a = if ax >= 0 && ay >= 0 && ax < adims[0] as i32 && ay < adims[1] as i32 { aux.load(ax, ay)[3] } else { 0. };
                                    let mut k = aux_a.max(p[7].max(p[8]));
                                    if p[7] > 0. {
                                        let lo_x = (p[0] - 0.001).ceil() + 0.5;
                                        let lo_y = (p[1] - 0.001).ceil() + 0.5;
                                        let hi_x = (p[2] + 0.001).floor() - 0.5;
                                        let hi_y = (p[3] + 0.001).floor() - 0.5;
                                        bend = [
                                            (whole[0] + bend[0]).max(lo_x).min(hi_x) - whole[0],
                                            (whole[1] + bend[1]).max(lo_y).min(hi_y) - whole[1],
                                        ];
                                        let min_side = ((p[2] - p[0]) / ds[0]).min((p[3] - p[1]) / ds[1]);
                                        let corner = [0.5 * min_side * ds[0], 0.5 * min_side * ds[1]];
                                        if (whole[0] < p[0] + corner[0] || whole[0] >= p[2] - corner[0])
                                            && (whole[1] < p[1] + corner[1] || whole[1] >= p[3] - corner[1])
                                        {
                                            k = cov;
                                        }
                                    }
                                    let sampled = tex.sample_level([(fpx + bend[0]) / tdims[0] as f32, (fpy + bend[1]) / tdims[1] as f32], 0.);
                                    let c = quantize4(scale4(sampled, cov));
                                    let inv = 1. - k * c[3];
                                    [dst[0] * inv + k * c[0], dst[1] * inv + k * c[1], dst[2] * inv + k * c[2], dst[3] * inv + k * c[3]]
                                }
                            };
                            staged[(py - y0) as usize * rw + (px - x0) as usize] = out;
                        }
                        qx += 2;
                    }
                    qy += 2;
                }
            }
            9 => {
                let tex = ref_resolve_tex(&step.bindings[0], Some(frame), textures, images)?;
                let u = resolve_uniform(&step.bindings[2])?;
                let v = resolve_uniform(&step.bindings[3])?;
                let sdf = ref_resolve_tex(&step.bindings[4], Some(frame), textures, images)?;
                let q = u4(resolve_uniform(&step.bindings[5])?, 0);
                let inv_scale = 1. / u[ul::DEVICE_SCALE];
                let (ox, oy) = (u[ul::ORIGIN_PX], u[ul::ORIGIN_PX + 1]);
                let tdims = tex.dims();
                let size = [tdims[0] as f32, tdims[1] as f32];
                let ds = disp_scale(u);
                let m = [v[0], v[1], v[2], v[3]];
                let rd = [v[16], v[17]];
                let ad = [v[10], v[11]];
                let r1r = [dot2([m[0], m[1]], rd), rd[0] * m[1] - rd[1] * m[0]];
                let r2r = [dot2([m[2], m[3]], rd), rd[0] * m[3] - rd[1] * m[2]];
                let r1a = [dot2([m[0], m[1]], ad), ad[0] * m[1] - ad[1] * m[0]];
                let r2a = [dot2([m[2], m[3]], ad), ad[0] * m[3] - ad[1] * m[2]];
                let rect = [v[18], v[19], v[20], v[21]];
                let content = rect[2] > 0.;
                let eval_pt = |px: i32, py: i32| [(px as f32 + 0.5 + ox) * inv_scale, (py as f32 + 0.5 + oy) * inv_scale];
                let mut qy = y0 & !1;
                while qy < y1 {
                    let mut qx = x0 & !1;
                    while qx < x1 {
                        let pts = [eval_pt(qx, qy), eval_pt(qx + 1, qy), eval_pt(qx, qy + 1), eval_pt(qx + 1, qy + 1)];
                        let ss = pts.map(|pt| ref_scene_sdf_tex(u, sdf, q, pt, false));
                        let d = ss.map(|s| s[0]);
                        let fw = quad_fwidth(d, 0.0001);
                        for (idx, (dx, dy)) in [(0, 0), (1, 0), (0, 1), (1, 1)].into_iter().enumerate() {
                            let (px, py) = (qx + dx, qy + dy);
                            if px < x0 || px >= x1 || py < y0 || py >= y1 { continue; }
                            let s = ss[idx];
                            let out = if s[3] < 0.001 {
                                [0.; 4]
                            } else {
                                let di = d[idx];
                                let n = [s[1], s[2]];
                                let cov = saturate(0.5 - di / fw[idx]);
                                let vr = [dot2(r1r, n) * ds[0], dot2(r2r, n) * ds[1]];
                                let va = [dot2(r2a, n) * ds[1], dot2(r1a, n) * ds[0]];
                                let (uv, pixels, corner) = if content {
                                    ([(pts[idx][0] - rect[0]) / rect[2], (pts[idx][1] - rect[1]) / rect[3]], size, [0., 0.])
                                } else {
                                    (
                                        [pts[idx][0] / u[ul::CANVAS_SIZE], pts[idx][1] / u[ul::CANVAS_SIZE + 1]],
                                        [u[ul::CANVAS_SIZE] * u[ul::DEVICE_SCALE], u[ul::CANVAS_SIZE + 1] * u[ul::DEVICE_SCALE]],
                                        [v[22], v[23]],
                                    )
                                };
                                let b_r = bevel(v[4], v[5], -di - v[6]);
                                let b_a = bevel(v[7], v[8], -di - v[9]);
                                let base = [uv[0] + b_r * vr[0], uv[1] + b_r * vr[1]];
                                let o = [b_a * va[0], b_a * va[1]];
                                let mut acc = [0.0f32; 3];
                                let mut sum = 0.0f32;
                                for k in 0..3 {
                                    let w = 1. - k as f32 * 0.33333334;
                                    let c = tex.sample_level([((base[0] + w * o[0]) * pixels[0] - corner[0]) / size[0], ((base[1] + w * o[1]) * pixels[1] - corner[1]) / size[1]], 0.);
                                    let ia = 1. / c[3].max(1e-6);
                                    acc[0] += c[0] * ia * w;
                                    acc[1] += c[1] * ia * (1. - w);
                                    sum += c[3];
                                }
                                for k in 0..4 {
                                    let w = k as f32 * 0.33333334;
                                    let c = tex.sample_level([((base[0] - w * o[0]) * pixels[0] - corner[0]) / size[0], ((base[1] - w * o[1]) * pixels[1] - corner[1]) / size[1]], 0.);
                                    let ia = 1. / c[3].max(1e-6);
                                    acc[1] += c[1] * ia * (1. - w);
                                    acc[2] += c[2] * ia * w;
                                    sum += c[3];
                                }
                                let a = ((s[3] * 0.14285715) * cov) * sum;
                                let rgb = [acc[0] * 0.5, acc[1] * 0.33333334, acc[2] * 0.5];
                                let edr = u[ul::EDR_SCALE];
                                let res = [rgb[0] * a * edr, rgb[1] * a * edr, rgb[2] * a * edr, a];
                                let (es, ee) = (v[12], v[13]);
                                let t = if ee != es { saturate((di - es) / (ee - es)) } else if di > es { 1. } else { 0. };
                                scale4(res, 1. - mix(v[14], v[15], t))
                            };
                            staged[(py - y0) as usize * rw + (px - x0) as usize] = out;
                        }
                        qx += 2;
                    }
                    qy += 2;
                }
            }
            21 => {
                let src = ref_resolve_tex(&step.bindings[0], Some(frame), textures, images)?;
                let p = resolve_uniform(&step.bindings[2])?;
                let (ox, oy) = (p[0] as i32, p[1] as i32);
                for py in y0..y1 {
                    for px in x0..x1 {
                        staged[(py - y0) as usize * rw + (px - x0) as usize] = src.load(px.wrapping_add(ox), py.wrapping_add(oy));
                    }
                }
            }
            22 => {
                let src = ref_resolve_tex(&step.bindings[0], Some(frame), textures, images)?;
                let kept = ref_resolve_tex(&step.bindings[1], Some(frame), textures, images)?;
                let p = resolve_uniform(&step.bindings[2])?;
                let (ox, oy, alpha) = (p[0] as i32, p[1] as i32, p[2]);
                for py in y0..y1 {
                    for px in x0..x1 {
                        staged[(py - y0) as usize * rw + (px - x0) as usize] =
                            mix4(kept.load(px.wrapping_sub(ox), py.wrapping_sub(oy)), src.load(px, py), alpha);
                    }
                }
            }
            _ => return None,
        }
        match step.target {
            Target::Frame => {
                for py in y0..y1 {
                    let row = (py - y0) as usize * rw;
                    for px in x0..x1 {
                        frame.store(px, py, staged[row + (px - x0) as usize], blend);
                    }
                }
            }
            Target::Texture(i, mip) => {
                let dst = textures.get_mut(i)?.mips.get_mut(mip as usize)?;
                let clamp_src = matches!(dst.data, MipData::Rgba8(_));
                for py in y0..y1 {
                    let row = (py - y0) as usize * rw;
                    for px in x0..x1 {
                        let s = staged[row + (px - x0) as usize];
                        let out = match blend {
                            Blend::Replace => s,
                            Blend::SourceOver => over4(
                                dst.get_unchecked(px as usize, py as usize),
                                if clamp_src { s.map(|v| v.clamp(0., 1.)) } else { s },
                            ),
                        };
                        dst.store(px as usize, py as usize, out);
                    }
                }
            }
            Target::Image => return None,
        }
        Some(())
    }

    fn ref_lens(painter: &Painter<'_>, image: &mut PictureLayer, bytes: &[u8], clip: Edges) -> Result<bool, PaintError> {
        let program = decode(bytes).ok_or(Error::Effect)?;
        if painter.flat_frost {
            return Ok(false);
        }
        if !clip.positive() {
            return Ok(true);
        }
        let full_edges = painter.screen().unwrap_or_else(|| crate::software::glass::edges(image.area()));
        let full = [
            (full_edges.right - full_edges.left).max(0.) as usize,
            (full_edges.bottom - full_edges.top).max(0.) as usize,
        ];
        if full[0] == 0 || full[1] == 0 {
            return Ok(true);
        }
        let mut draw_bounds: Option<Edges> = None;
        for step in &program.steps {
            if step.target == Target::Frame
                && let StepKind::Draw { area: Some([x, y, w, h]), .. } = step.kind
            {
                let rect = Edges {
                    left: f64::from(x.floor()),
                    top: f64::from(y.floor()),
                    right: f64::from((x + w).ceil()),
                    bottom: f64::from((y + h).ceil()),
                };
                draw_bounds = Some(match draw_bounds {
                    Some(old) => Edges {
                        left: old.left.min(rect.left),
                        top: old.top.min(rect.top),
                        right: old.right.max(rect.right),
                        bottom: old.bottom.max(rect.bottom),
                    },
                    None => rect,
                });
            }
        }
        let Some(draw_bounds) = draw_bounds else {
            return Ok(true);
        };
        let draw_part = draw_bounds
            .intersect(crate::software::glass::edges(image.area()))
            .intersect(full_edges)
            .intersect(clip);
        if !draw_part.positive() {
            return Ok(true);
        }
        let work_rect = Edges {
            left: (f64::from(program.bounds[0]).floor() - 2.).min(draw_bounds.left),
            top: (f64::from(program.bounds[1]).floor() - 2.).min(draw_bounds.top),
            right: (f64::from(program.bounds[0] + program.bounds[2]).ceil() + 2.).max(draw_bounds.right),
            bottom: (f64::from(program.bounds[1] + program.bounds[3]).ceil() + 2.).max(draw_bounds.bottom),
        }
        .intersect(full_edges);
        if !work_rect.positive() {
            return Ok(true);
        }
        let merged;
        let backdrop = if painter.behind.is_some() {
            let Some(layer) = painter.below(image, work_rect)? else {
                return Ok(false);
            };
            merged = layer;
            &merged
        } else {
            &*image
        };
        let src_area = backdrop.area();
        let left = work_rect.left as i64;
        let top = work_rect.top as i64;
        let width = (work_rect.right as i64 - left) as usize;
        let height = (work_rect.bottom as i64 - top) as usize;
        let stride = (src_area.columns.end - src_area.columns.start) as usize;
        let src = backdrop.bgra().as_chunks::<4>().0;
        let mut rgba = vec![0u8; width * height * 4];
        for y in 0..height {
            let sy = top + y as i64 - src_area.rows.start;
            if sy < 0 || sy >= src_area.rows.end - src_area.rows.start { continue; }
            let src_row = sy as usize * stride;
            let dst_row = y * width * 4;
            for x in 0..width {
                let sx = left + x as i64 - src_area.columns.start;
                if sx < 0 || sx >= stride as i64 { continue; }
                let [b, g, r, a] = src[src_row + sx as usize];
                let out = dst_row + x * 4;
                rgba[out] = r;
                rgba[out + 1] = g;
                rgba[out + 2] = b;
                rgba[out + 3] = a;
            }
        }
        let mut frame = RefFrame { full, origin: [left as i32, top as i32], width, height, rgba };
        let mut images = Vec::with_capacity(program.images.len());
        for def in &program.images {
            let buf = match &def.content {
                ImageContent::Pixels(bytes) => TextureBuf::from_bytes(def.desc, bytes),
                ImageContent::Steps { textures, steps } => {
                    let mut inner_textures: Vec<_> = textures.iter().copied().map(ref_new_tex).collect();
                    let mut out = ref_new_tex(def.desc);
                    for step in steps {
                        ref_run_compute(step, None, &mut inner_textures, &images, Some(&mut out)).ok_or(Error::Effect)?;
                    }
                    out
                }
            };
            images.push(buf);
        }
        let mut textures: Vec<_> = program.textures.iter().copied().map(ref_new_tex).collect();
        for step in &program.steps {
            match step.kind {
                StepKind::Compute { .. } => {
                    ref_run_compute(step, Some(&frame), &mut textures, &images, None).ok_or(Error::Effect)?;
                }
                StepKind::Draw { .. } => {
                    ref_run_draw(step, &mut frame, &mut textures, &images).ok_or(Error::Effect)?;
                }
            }
        }
        let write_rect = Edges {
            left: draw_part.left.floor(),
            top: draw_part.top.floor(),
            right: draw_part.right.ceil(),
            bottom: draw_part.bottom.ceil(),
        };
        let wl = write_rect.left as i64;
        let wt = write_rect.top as i64;
        let ww = (write_rect.right as i64 - wl) as usize;
        let wh = (write_rect.bottom as i64 - wt) as usize;
        let mut bgra = vec![0u8; ww * wh * 4];
        for y in 0..wh {
            let fy = (wt + y as i64 - top) as usize;
            let src_row = fy * width * 4;
            let dst_row = y * ww * 4;
            for x in 0..ww {
                let fx = (wl + x as i64 - left) as usize;
                let s = src_row + fx * 4;
                let d = dst_row + x * 4;
                bgra[d] = frame.rgba[s + 2];
                bgra[d + 1] = frame.rgba[s + 1];
                bgra[d + 2] = frame.rgba[s];
                bgra[d + 3] = frame.rgba[s + 3];
            }
        }
        let source = Image::new(&bgra, ww, wh, ww * 4).ok_or(Error::Geometry)?;
        let mut layer = PictureLayer::covering(write_rect.points(1.))?;
        layer.draw_pixels(source, write_rect.points(1.), Affine::IDENTITY, true, None, None)?;
        if draw_part != write_rect {
            let coverage = polygon_coverage(&[corners(draw_part)], false, layer.area());
            layer.ink().canvas_mut().keep(&coverage);
            image.composite(&layer, 1.)?;
        } else {
            let area = Area { columns: wl..wl + ww as i64, rows: wt..wt + wh as i64 };
            image.ink().canvas_mut().replace(&area, layer.ink().canvas());
        }
        Ok(true)
    }

    #[test]
    fn randomized_path_bvh_and_jfa_and_blur_match_scalar_reference_bit_for_bit() {
        let mut rng = Rng(0x5555_aaaa_3333_cccc);
        let mut pool = Vec::new();
        for case in 0..100 {
            let w = 12 + (rng.next() % 44) as usize;
            let h = 12 + (rng.next() % 44) as usize;
            let count = 1 + (rng.next() % 180) as usize;
            let pixel = rng.f32(0.25, 2.5);
            let mut storage = vec![0.0f32; (count + 1) * 4];
            storage[0] = count as f32;
            storage[1] = pixel;
            let mut prev = [rng.f32(-5., w as f32 * pixel + 5.), rng.f32(-5., h as f32 * pixel + 5.)];
            let first = prev;
            for i in 1..=count {
                let next_pt = if i == count {
                    first
                } else if rng.next().is_multiple_of(8) {
                    [rng.f32(-5., w as f32 * pixel + 5.), prev[1]]
                } else {
                    [rng.f32(-5., w as f32 * pixel + 5.), rng.f32(-5., h as f32 * pixel + 5.)]
                };
                storage[i * 4] = prev[0];
                storage[i * 4 + 1] = prev[1];
                storage[i * 4 + 2] = next_pt[0];
                storage[i * 4 + 3] = next_pt[1];
                prev = next_pt;
            }
            let desc = TextureDesc { width: w as u32, height: h as u32, format: Format::R32F, mips: 1 };
            let step = Step {
                entry: 14,
                target: Target::Texture(0, 0),
                kind: StepKind::Compute { workgroups: [(w as u32).div_ceil(8), (h as u32).div_ceil(8)] },
                bindings: vec![Binding::Storage(storage), Binding::Target],
            };
            let mut got_tex = vec![TextureBuf::lazy(desc)];
            let mut want_tex = vec![ref_new_tex(desc)];
            run_compute(&step, None, &mut got_tex, &[], None, &mut pool).unwrap();
            ref_run_compute(&step, None, &mut want_tex, &[], None).unwrap();
            let (MipData::R32F(g), MipData::R32F(r)) = (&got_tex[0].mips[0].data, &want_tex[0].mips[0].data) else { panic!() };
            for (idx, (a, b)) in g.iter().zip(r.iter()).enumerate() {
                assert_eq!(a.to_bits(), b.to_bits(), "entry 14 mismatch case={case} idx={idx}: {a} != {b}");
            }
        }

        for case in 0..60 {
            let w = 8 + (rng.next() % 40) as usize;
            let h = 8 + (rng.next() % 40) as usize;
            let desc = TextureDesc { width: w as u32, height: h as u32, format: Format::R32F, mips: 1 };
            let mut src_mip = Mip::new(w, h, Format::R32F);
            if let MipData::R32F(f) = &mut src_mip.data {
                for v in f.iter_mut() {
                    *v = rng.f32(-30., 30.);
                }
            }
            let src_tex = TextureBuf { mips: vec![src_mip] };
            let (dx, dy) = match case % 3 {
                0 => (1.0f32, 0.0f32),
                1 => (0.0f32, 1.0f32),
                _ => (1.0f32, 1.0f32),
            };
            let sigma = rng.f32(0.5, 4.5);
            let step = Step {
                entry: 15,
                target: Target::Texture(0, 0),
                kind: StepKind::Compute { workgroups: [(w as u32).div_ceil(8), (h as u32).div_ceil(8)] },
                bindings: vec![
                    Binding::Uniform(vec![dx, dy, sigma, 0., 0., 0., 0., 0., 0., 0., 0., 0., 0., 0., 0., 0.]),
                    Binding::Target,
                    Binding::Image(0),
                ],
            };
            let images = [src_tex];
            let mut got_tex = vec![TextureBuf::lazy(desc)];
            let mut want_tex = vec![ref_new_tex(desc)];
            run_compute(&step, None, &mut got_tex, &images, None, &mut pool).unwrap();
            ref_run_compute(&step, None, &mut want_tex, &images, None).unwrap();
            let (MipData::R32F(g), MipData::R32F(r)) = (&got_tex[0].mips[0].data, &want_tex[0].mips[0].data) else { panic!() };
            for (idx, (a, b)) in g.iter().zip(r.iter()).enumerate() {
                assert_eq!(a.to_bits(), b.to_bits(), "entry 15 mismatch case={case} idx={idx}: {a} != {b}");
            }
        }

        for case in 0..100 {
            let w = 10 + (rng.next() % 40) as usize;
            let h = 10 + (rng.next() % 40) as usize;
            let mut mask_bytes = vec![0u8; w * h];
            let mode = case % 4;
            for y in 0..h {
                for x in 0..w {
                    mask_bytes[y * w + x] = match mode {
                        0 => if (x as i32 - w as i32 / 2).pow(2) + (y as i32 - h as i32 / 2).pow(2) < ((w.min(h) / 3) as i32).pow(2) { 255 } else { 0 },
                        1 => (rng.next() >> 56) as u8,
                        2 => 0,
                        _ => if x > 2 && x + 2 < w && y > 2 && y + 2 < h { ((x * 17 + y * 29) & 255) as u8 } else { 0 },
                    };
                }
            }
            let mask_desc = TextureDesc { width: w as u32, height: h as u32, format: Format::R8, mips: 1 };
            let seed_desc = TextureDesc { width: w as u32, height: h as u32, format: Format::Rgba8, mips: 1 };
            let dist_desc = TextureDesc { width: w as u32, height: h as u32, format: Format::R32F, mips: 1 };
            let images = [TextureBuf::from_bytes(mask_desc, &mask_bytes)];
            let wg = [(w as u32).div_ceil(8), (h as u32).div_ceil(8)];
            let thresh = 0.5f32;
            let mut steps = vec![Step {
                entry: 23,
                target: Target::Texture(0, 0),
                kind: StepKind::Compute { workgroups: wg },
                bindings: vec![Binding::Uniform(vec![thresh, 0., 0., 0.]), Binding::Target, Binding::Image(0)],
            }];
            let (mut from, mut into) = (0usize, 1usize);
            let mut jump = (w.max(h).next_power_of_two() / 2).max(1);
            while jump >= 1 {
                steps.push(Step {
                    entry: 24,
                    target: Target::Texture(into, 0),
                    kind: StepKind::Compute { workgroups: wg },
                    bindings: vec![
                        Binding::Uniform(vec![jump as f32, thresh, 0., 0.]),
                        Binding::Target,
                        Binding::Image(0),
                        Binding::Texture(from),
                    ],
                });
                std::mem::swap(&mut from, &mut into);
                if jump == 1 {
                    break;
                }
                jump /= 2;
            }
            steps.push(Step {
                entry: 25,
                target: Target::Texture(2, 0),
                kind: StepKind::Compute { workgroups: wg },
                bindings: vec![
                    Binding::Uniform(vec![thresh, rng.f32(0.5, 2.0), 0., 0.]),
                    Binding::Target,
                    Binding::Image(0),
                    Binding::Texture(from),
                ],
            });
            let mut got_tex = vec![TextureBuf::lazy(seed_desc), TextureBuf::lazy(seed_desc), TextureBuf::lazy(dist_desc)];
            let mut want_tex = vec![ref_new_tex(seed_desc), ref_new_tex(seed_desc), ref_new_tex(dist_desc)];
            for step in &steps {
                run_compute(step, None, &mut got_tex, &images, None, &mut pool).unwrap();
                ref_run_compute(step, None, &mut want_tex, &images, None).unwrap();
            }
            let (MipData::R32F(g), MipData::R32F(r)) = (&got_tex[2].mips[0].data, &want_tex[2].mips[0].data) else { panic!() };
            for (idx, (a, b)) in g.iter().zip(r.iter()).enumerate() {
                assert_eq!(a.to_bits(), b.to_bits(), "JFA mismatch case={case} idx={idx}: {a} != {b}");
            }
        }
    }

    #[test]
    fn randomized_end_to_end_lens_programs_match_scalar_reference_bit_for_bit() {
        let mut rng = Rng(0xfeed_face_cafe_babe);
        let display = Display::default();
        let list = DisplayList::default();
        let runtime = RuntimeFrame { display: &display, resources: &() };

        for case in 0..100 {
            let scale = [1.0, 1.5, 2.0][(rng.next() % 3) as usize];
            let vw = (72 + (rng.next() % 64)) as f64;
            let vh = (56 + (rng.next() % 48)) as f64;
            let vp = Frame { x: 0., y: 0., width: vw, height: vh };
            let pw = (vw * scale).ceil() as usize;
            let ph = (vh * scale).ceil() as usize;
            let mut base = PictureLayer::covering(Frame { x: 0., y: 0., width: pw as f64, height: ph as f64 }).unwrap();
            let mut bg = vec![0u8; pw * ph * 4];
            for y in 0..ph {
                for x in 0..pw {
                    let off = (y * pw + x) * 4;
                    bg[off] = ((x * 9 + y * 5 + case * 13) & 255) as u8;
                    bg[off + 1] = ((x * 3 + y * 11 + case * 7) & 255) as u8;
                    bg[off + 2] = ((x * 15 + y * 2 + case * 19) & 255) as u8;
                    bg[off + 3] = 255;
                }
            }
            base.ink().canvas_mut().replace_bytes(&bg);

            let dark = rng.next().is_multiple_of(2);
            let style = GlassStyle {
                lens: true,
                baked: false,
                dark,
                follows_system: true,
                radius: Some(12.),
                tint: None,
                strength: 0.3,
                border: true,
                shadow: true,
                force_blur: false,
                custom_tint: false,
                clip: false,
                clear: rng.next().is_multiple_of(4),
                elevation: None,
                outline_blur: None,
                flatten: None,
                clarity: None,
                lens_depth: None,
            };
            let tint = rng.next().is_multiple_of(2).then(|| [
                rng.f32(0.1, 0.9) as f64,
                rng.f32(0.1, 0.9) as f64,
                rng.f32(0.1, 0.9) as f64,
                rng.f32(0.2, 0.8) as f64,
            ]);

            let programs: Vec<Vec<u8>> = match case % 6 {
                0 => {
                    let fx = rng.f32(6., (vw as f32 * 0.35).max(8.)) as f64;
                    let fy = rng.f32(6., (vh as f32 * 0.35).max(8.)) as f64;
                    let fw = rng.f32(24., (vw as f32 - fx as f32 - 4.).max(25.)) as f64;
                    let fh = rng.f32(18., (vh as f32 - fy as f32 - 4.).max(19.)) as f64;
                    let opacity = if rng.next().is_multiple_of(3) { 0.7 } else { 1.0 };
                    vec![program(style, tint, Frame { x: fx, y: fy, width: fw, height: fh }, 10., vp, scale, true, opacity).unwrap()]
                }
                1 => {
                    let panels = [
                        Panel { frame: Frame { x: 8., y: 12., width: 26., height: 24. }, radius: 12., stretch: [1.; 2], path: None },
                        Panel { frame: Frame { x: 38., y: 12., width: 26., height: 24. }, radius: 12., stretch: [1.; 2], path: None },
                    ];
                    vec![group_program(style, tint, &panels, 10., vp, scale, 1., true, 1.).unwrap()]
                }
                2 => {
                    let badge = "M0 0H40V22H24L20 28L16 22H0Z";
                    vec![program_with_path(style, tint, Frame { x: 10., y: 8., width: 48., height: 36. }, 0., [1.; 2], vp, scale, 1., true, 1., Some(badge)).unwrap()]
                }
                3 => {
                    let panels = [
                        Panel { frame: Frame { x: 8., y: 10., width: 24., height: 24. }, radius: 10., stretch: [1.; 2], path: None },
                        Panel { frame: Frame { x: 36., y: 10., width: 28., height: 24. }, radius: 0., stretch: [1.; 2], path: Some("M0 0H30V20H0Z") },
                    ];
                    vec![group_program(style, tint, &panels, 8., vp, scale, 1., true, 1.).unwrap()]
                }
                4 => {
                    let titles = SegmentTitles {
                        labels: vec!["A".into(), "B".into()],
                        glass: Some("xl".into()),
                        value: (rng.next() % 2) as f64,
                        ..Default::default()
                    };
                    let seg_vp = Frame { x: 0., y: 0., width: vw.max(120.), height: vh.max(64.) };
                    if seg_vp.width == vw && seg_vp.height == vh {
                        vec![segment_program(
                            &titles,
                            Frame { x: 4., y: 10., width: vw - 8., height: 36. },
                            vp,
                            scale,
                            1.,
                            dark,
                            true,
                            |_, _, pt, _, read| {
                                Some((
                                    20.,
                                    read.then(|| Coverage {
                                        pixels: vec![180; 16],
                                        bounds: [(pt[0] * scale as f32) as i32, (pt[1] * scale as f32) as i32, 4, 4],
                                    }),
                                ))
                            },
                        )
                        .unwrap()]
                    } else {
                        vec![program(style, tint, Frame { x: 10., y: 10., width: 44., height: 26. }, 12., vp, scale, true, 1.).unwrap()]
                    }
                }
                _ => {
                    let look = TabLook {
                        command: 0,
                        row: Frame { x: 6., y: 12., width: vw - 12., height: 32. },
                        frame: Frame { x: 18., y: 14., width: 28., height: 28. },
                        bar: Frame { x: 6., y: 12., width: vw - 12., height: 32. },
                        size: [28., 28.],
                        optics: 1.,
                        lift: 1.,
                        opacity: 1.,
                        dark,
                        whole: false,
                        on_glass: true,
                        picked: true,
                    };
                    tab_programs(&look, Affine::IDENTITY, vp, scale, 1.).unwrap()
                }
            };

            let clip_mode = rng.next() % 5;
            let clip = match clip_mode {
                0 => crate::software::glass::edges(base.area()),
                1 => Edges {
                    left: (pw as f64 * 0.2).floor(),
                    top: (ph as f64 * 0.15).floor(),
                    right: (pw as f64 * 0.8).floor(),
                    bottom: (ph as f64 * 0.75).floor(),
                },
                2 => Edges {
                    left: (pw as f64 * 0.15) + 0.3,
                    top: (ph as f64 * 0.15) + 0.65,
                    right: (pw as f64 * 0.85) - 0.2,
                    bottom: (ph as f64 * 0.8) - 0.4,
                },
                3 => Edges {
                    left: pw as f64 + 5.,
                    top: 0.,
                    right: pw as f64 + 20.,
                    bottom: 20.,
                },
                _ => Edges {
                    left: 3.,
                    top: 5.,
                    right: (pw as f64 * 0.65).floor(),
                    bottom: (ph as f64 * 0.6).floor(),
                },
            };

            let use_behind = rng.next().is_multiple_of(5);
            let behind_holder;
            let mut got_img;
            let mut want_img;
            let painter = if use_behind {
                let child = base.empty();
                got_img = child.clone();
                want_img = child;
                behind_holder = crate::software::Behind { layer: &base, place: Affine::IDENTITY, parent: None };
                Painter {
                    list,
                    runtime,
                    glyphs: None,
                    pictures: None,
                    shades: None,
                    scale,
                    page_scale: scale,
                    fade: 1.,
                    effects: true,
                    rounded_clip: false,
                    transformed: false,
                    placed: false,
                    moved: Affine::IDENTITY,
                    projected: false,
                    depth: 0,
                    flat_frost: false,
                    behind: Some(&behind_holder),
                }
            } else {
                got_img = base.clone();
                want_img = base;
                Painter {
                    list,
                    runtime,
                    glyphs: None,
                    pictures: None,
                    shades: None,
                    scale,
                    page_scale: scale,
                    fade: 1.,
                    effects: true,
                    rounded_clip: false,
                    transformed: false,
                    placed: false,
                    moved: Affine::IDENTITY,
                    projected: false,
                    depth: 0,
                    flat_frost: false,
                    behind: None,
                }
            };

            for prog in &programs {
                let got_res = painter.lens(&mut got_img, prog, clip);
                let want_res = ref_lens(&painter, &mut want_img, prog, clip);
                assert_eq!(got_res, want_res, "lens result mismatch case={case}");
            }
            assert_eq!(
                got_img.bgra(),
                want_img.bgra(),
                "lens pixel mismatch case={case} kind={} scale={scale} clip_mode={clip_mode} behind={use_behind}",
                case % 6
            );
        }
    }

    #[test]
    fn entry15_vertical_blur_ring_matches_reference_bit_for_bit() {
        let mut rng = Rng(0x243f_6a88_85a3_08d3);
        let mut pool = Vec::new();
        let cases: &[(usize, usize, usize, usize, f32)] = &[
            (1, 1, 1, 1, 1.0),
            (1, 1, 5, 1, 2.0),
            (8, 3, 8, 3, 3.0),
            (8, 3, 12, 3, 3.0),
            (16, 40, 16, 40, 1.0),
            (16, 40, 22, 40, 2.5),
            (32, 32, 32, 32, 0.0),
            (32, 32, 32, 32, -1.0),
            (32, 32, 32, 32, f32::NAN),
            (32, 32, 40, 32, 0.34),
            (256, 256, 256, 256, 4.0),
            (256, 256, 264, 256, 3.0),
        ];
        let edges: &[f32] = &[
            0.0,
            -0.0,
            f32::MIN_POSITIVE,
            1e-40,
            -1e-40,
            0.5,
            65504.0,
            65520.0,
            -65520.0,
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::NAN,
        ];
        for (case_idx, &(sw, sh, dw, dh, sigma)) in cases.iter().enumerate() {
            let mut src_mip = Mip::new(sw, sh, Format::R32F);
            if let MipData::R32F(f) = &mut src_mip.data {
                for (i, v) in f.iter_mut().enumerate() {
                    *v = if case_idx < 10 && i % 7 == 0 {
                        edges[i % edges.len()]
                    } else {
                        rng.f32(-30.0, 30.0)
                    };
                }
            }
            let images = [TextureBuf { mips: vec![src_mip] }];
            let desc = TextureDesc { width: dw as u32, height: dh as u32, format: Format::R32F, mips: 1 };
            let step = Step {
                entry: 15,
                target: Target::Texture(0, 0),
                kind: StepKind::Compute { workgroups: [(dw as u32).div_ceil(8), (dh as u32).div_ceil(8)] },
                bindings: vec![
                    Binding::Uniform(vec![0.0, 1.0, sigma, 0., 0., 0., 0., 0., 0., 0., 0., 0., 0., 0., 0., 0.]),
                    Binding::Target,
                    Binding::Image(0),
                ],
            };
            let mut got_tex = vec![TextureBuf::lazy(desc)];
            let mut want_tex = vec![ref_new_tex(desc)];
            run_compute(&step, None, &mut got_tex, &images, None, &mut pool).unwrap();
            ref_run_compute(&step, None, &mut want_tex, &images, None).unwrap();
            let (MipData::R32F(g), MipData::R32F(r)) = (&got_tex[0].mips[0].data, &want_tex[0].mips[0].data) else {
                panic!()
            };
            for (idx, (a, b)) in g.iter().zip(r.iter()).enumerate() {
                assert_eq!(a.to_bits(), b.to_bits(), "case={case_idx} ({sw}x{sh}->{dw}x{dh} s={sigma}) idx={idx}: {a} != {b}");
            }
        }
        let mut src_mip = Mip::new(8, 8, Format::R32F);
        if let MipData::R32F(f) = &mut src_mip.data {
            f.fill(1.0);
        }
        let images = [TextureBuf { mips: vec![src_mip] }];
        let desc = TextureDesc { width: 8, height: 8, format: Format::R32F, mips: 1 };
        let step = Step {
            entry: 15,
            target: Target::Texture(0, 0),
            kind: StepKind::Compute { workgroups: [0, 1] },
            bindings: vec![
                Binding::Uniform(vec![0.0, 1.0, 2.0, 0., 0., 0., 0., 0., 0., 0., 0., 0., 0., 0., 0., 0.]),
                Binding::Target,
                Binding::Image(0),
            ],
        };
        let mut got_tex = vec![TextureBuf::lazy(desc)];
        let mut want_tex = vec![ref_new_tex(desc)];
        run_compute(&step, None, &mut got_tex, &images, None, &mut pool).unwrap();
        ref_run_compute(&step, None, &mut want_tex, &images, None).unwrap();
        let (MipData::R32F(g), MipData::R32F(r)) = (&got_tex[0].mips[0].data, &want_tex[0].mips[0].data) else {
            panic!()
        };
        for (idx, (a, b)) in g.iter().zip(r.iter()).enumerate() {
            assert_eq!(a.to_bits(), b.to_bits(), "empty workgroups idx={idx}");
        }
    }
}
