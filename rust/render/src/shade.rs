use crate::passes::{self, U8_NORM, par_strips, par_strips_with, par_workers, strip_rows};
use std::{array::from_fn, f32::consts::TAU, ops::Range};

pub type Color = [f32; 4];
pub type Arguments = [Color; 8];

fn number(value: f32, fallback: f32) -> f32 {
    if value != 0. { value } else { fallback }
}

fn positive(value: f32, fallback: f32) -> f32 {
    if value > 0. { value } else { fallback }
}

fn premultiplied([r, g, b, a]: Color, fallback: Color) -> Color {
    if a > 0. { [r * a, g * a, b * a, a] } else { fallback }
}

const WHITE: Color = [1.; 4];
const CLEAR: Color = [0.; 4];
const GRAY: [f32; 3] = [0.2126, 0.7152, 0.0722];
const RINGS: usize = 3;
const RAYS: usize = 12;
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Builtin {
    Grayscale,
    Tint,
    Shimmer,
    Noise,
    Wave,
    Ripple,
    Pixellate,
    Mosaic,
    Glow,
    Identity,
    Scatter,
}

impl Builtin {
    pub fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "grayscale" => Self::Grayscale,
            "tint" => Self::Tint,
            "shimmer" => Self::Shimmer,
            "noise" => Self::Noise,
            "wave" => Self::Wave,
            "ripple" => Self::Ripple,
            "pixellate" => Self::Pixellate,
            "mosaic" => Self::Mosaic,
            "glow" => Self::Glow,
            "identity" => Self::Identity,
            "scatter" => Self::Scatter,
            _ => return None,
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Grayscale => "grayscale",
            Self::Tint => "tint",
            Self::Shimmer => "shimmer",
            Self::Noise => "noise",
            Self::Wave => "wave",
            Self::Ripple => "ripple",
            Self::Pixellate => "pixellate",
            Self::Mosaic => "mosaic",
            Self::Glow => "glow",
            Self::Identity => "identity",
            Self::Scatter => "scatter",
        }
    }

    pub fn code(self) -> u32 {
        match self {
            Self::Grayscale => 0,
            Self::Tint => 1,
            Self::Shimmer => 2,
            Self::Noise => 3,
            Self::Wave => 4,
            Self::Ripple => 5,
            Self::Pixellate => 6,
            Self::Mosaic => 7,
            Self::Glow => 8,
            Self::Identity => 10,
            Self::Scatter => 11,
        }
    }
}

pub struct BuiltinShade<'a> {
    pub kind: Builtin,
    pub time: f32,
    pub size: [f32; 2],
    pub arguments: Arguments,
    pub starts: &'a [f32],
    pub columns: usize,
    pub passes: &'a [f32],
}

pub struct Content<'a> {
    pub pixels: &'a [[u8; 4]],
    pub columns: usize,
    pub rows: usize,
    pub origin: [f32; 2],
    pub density: [f32; 2],
}

fn floor(v: f32) -> f32 {
    let whole = v as i32 as f32;
    if whole > v { whole - 1. } else { whole }
}

fn length([x, y]: [f32; 2]) -> f32 {
    (x * x + y * y).sqrt()
}

fn smoothstep(from: f32, to: f32, x: f32) -> f32 {
    let t = ((x - from) / (to - from)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

fn scatter_hash(n: u32) -> f32 {
    let n = (n << 13) ^ n;
    let n = n.wrapping_mul(n.wrapping_mul(n).wrapping_mul(15731).wrapping_add(789_221)).wrapping_add(1_376_312_589);
    (n & 0x7fff_ffff) as f32 / 0x7fff_ffff as f32
}

fn scatter_noise(x: f32, salt: u32) -> f32 {
    let cell = floor(x);
    let f = x - cell;
    let i = (cell as i32).wrapping_add(4096) as u32;
    let (a, b) = (scatter_hash(i.wrapping_mul(7).wrapping_add(salt)), scatter_hash(i.wrapping_add(1).wrapping_mul(7).wrapping_add(salt)));
    a + (b - a) * (f * f * (3. - 2. * f))
}

struct Piece {
    center: [f32; 2],
    scale: f32,
    alpha: f32,
    glow: f32,
}

struct Scatter {
    grid: [u32; 2],
    block: f32,
    salt: u32,
    time: f32,
    arguments: Arguments,
    direction: [f32; 2],
    far: f32,
}

impl Scatter {
    fn new(shade: &BuiltinShade<'_>, grid: [u32; 2], block: f32, salt: u32) -> Self {
        let mut a = shade.arguments;
        for v in &mut a[1][..3] {
            *v = v.max(0.);
        }
        a[3][1] = a[3][1].clamp(0., 1.);
        a[4][2] = a[4][2].clamp(0., 2.);
        a[4][3] = a[4][3].max(0.);
        let low = positive(a[5][0], 0.5);
        a[5] = [low, a[5][1].max(low), a[5][2].clamp(0., 0.99), a[5][3].max(0.)];
        a[6] = [positive(a[6][0], 1.), positive(a[6][1], 1.), a[6][2], positive(a[6][3], 1.)];
        a[7][1] = a[7][1].max(0.001);
        let [x, y, ..] = a[2];
        let given = length([x, y]);
        let direction = if given > 0. { [x / given, y / given] } else { [1., 0.] };
        let [w, h] = shade.size;
        let far = length([x.abs().max((x - w).abs()), y.abs().max((y - h).abs())]).max(1.);
        Self { grid, block, salt, time: shade.time, arguments: a, direction, far }
    }

    fn piece(&self, index: u32, origin: [f32; 2]) -> Option<Piece> {
        let a = &self.arguments;
        let cell = [(index % self.grid[0]) as f32, (index / self.grid[0]) as f32];
        let key = index.wrapping_mul(8).wrapping_add(self.salt);
        let r = |i| scatter_hash(key.wrapping_add(i));
        let [sweep, ragged, jitter, sway] = a[1];
        let [kick, floor_share, ..] = a[3];
        let [_, _, spread, drag] = a[4];
        let [low, high, fade_from, ramp] = a[5];
        let [scale_from, scale_to, glow_amount, glow_until] = a[6];
        let mut center = origin.map(|v| v + 0.5 * self.block);
        let still = || Some(Piece { center, scale: 1., alpha: 1., glow: 0. });
        let age_at = |front: f32, noise: f32, delay: f32| {
            let moment = ((0.64 * front + ragged * noise + jitter * delay) / (0.64 + ragged + jitter)).clamp(0., 1.);
            self.time - sweep * moment
        };
        let settled = |front| {
            if age_at(front, -0.001, 0.) <= 0. {
                return Some(still());
            }
            let latest = age_at(front, 1.001, 1.);
            let life = (low + (high - low)).max(a[7][1] * (0.7 + 0.6));
            (latest >= ramp && latest - ramp * 0.5 >= life).then_some(None)
        };
        let (front, wave, wind, bias) = if a[2][2] > 0. {
            let middle = [a[2][0], a[2][1]];
            let rel: [f32; 2] = from_fn(|i| (cell[i] + 0.5) * self.block - middle[i]);
            let distance = length(rel);
            let front = distance / self.far;
            if let Some(piece) = settled(front) {
                return piece;
            }
            let outward = if distance > 0.001 { rel.map(|v| v / distance) } else { [0., 1.] };
            let turn = rel[1].atan2(rel[0]) / TAU + 0.5;
            let wave = scatter_noise(turn * 11., self.salt.wrapping_add(41)) * 0.6 + scatter_noise(turn * 37. + front * 4., self.salt.wrapping_add(53)) * 0.4 - 0.5;
            (front, wave, outward.map(|v| v * a[4][0]), outward.map(|v| v * a[3][2]))
        } else {
            let direction = self.direction;
            let n: [f32; 2] = from_fn(|i| (cell[i] + 0.5) / self.grid[i] as f32);
            let front = (((n[0] - 0.5) * direction[0] + (n[1] - 0.5) * direction[1]) / (0.5 * (direction[0].abs() + direction[1].abs())) + 1.) * 0.5;
            if let Some(piece) = settled(front) {
                return piece;
            }
            let (across, along) = (1. - front, n[0] * direction[1].abs() + n[1] * direction[0].abs());
            let wave = scatter_noise((along + across * 0.35) * 5., self.salt.wrapping_add(11)) * 0.65 + scatter_noise(along * 19. - across * 3., self.salt.wrapping_add(29)) * 0.35 - 0.5;
            (front, wave, [a[4][0], a[4][1]], [a[3][2], a[3][3]])
        };
        let age = age_at(front, wave + 0.5, r(0));
        let own = if age <= 0. { 0. } else if ramp > 0. && age < ramp { age * age / (2. * ramp) } else { age - ramp * 0.5 };
        if own <= 0. {
            return still();
        }
        let life = r(1);
        if r(6) >= 1. - a[7][0] {
            let progress = own / (a[7][1] * (0.7 + 0.6 * life));
            if progress >= 1. {
                return None;
            }
            let pull = length(wind);
            if pull > 0. {
                for i in 0..2 {
                    center[i] += wind[i] / pull * 4. * progress * progress;
                }
            }
            return Some(Piece { center, scale: 1. - progress * progress, alpha: 1. - progress, glow: (1. - progress) * glow_amount * 0.55 });
        }
        let progress = own / (low + (high - low) * life);
        if progress >= 1. {
            return None;
        }
        let (sin, cos) = (r(2) * TAU).sin_cos();
        let strength = kick * (floor_share + (1. - floor_share) * r(3));
        let push = [cos * strength + bias[0] * kick, sin * strength + bias[1] * kick];
        let pull = wind.map(|v| v * (1. - spread * 0.5 + spread * r(4)));
        let swing = sway * progress * progress;
        let swing = [(own * 5.3 + r(5) * TAU).sin() * swing, (own * 4.1 + life * TAU).cos() * swing];
        for i in 0..2 {
            center[i] += swing[i] + if drag > 0.0001 {
                let terminal = pull[i] / drag;
                terminal * own + (push[i] - terminal) * ((1. - (-drag * own).exp()) / drag)
            } else {
                push[i] * own + 0.5 * pull[i] * own * own
            };
        }
        let scale = scale_from + (scale_to - scale_from) * smoothstep(0., 1., progress);
        Some(Piece { center, scale, alpha: 1. - smoothstep(fade_from, 1., progress), glow: (1. - smoothstep(0., glow_until, progress)) * glow_amount })
    }
}

#[cfg(test)]
fn lit([r, g, b, a]: Color, change: impl Fn(usize) -> f32) -> Color {
    let channels = [r, g, b];
    let [r, g, b] = from_fn(|i| (channels[i] + change(i)).max(0.).min(a));
    [r, g, b, a]
}

struct ScatterRow<'a> {
    first: &'a [[u8; 4]],
    second: &'a [[u8; 4]],
    columns: usize,
    above: f32,
    below: f32,
}

impl ScatterRow<'_> {
    fn covered(&self, x: f32) -> bool {
        if !(x > -1. && x < self.columns as f32) {
            return false;
        }
        let left = (x + 1.) as i32 - 1;
        let right = x - left as f32;
        if right >= 0. && right < 1. && self.above > 0. && self.below >= 0.
            && self.first.get(left as usize).is_some_and(|p| p[3] != 0)
        {
            return true;
        }
        self.sample::<1>(x)[0] > 0.
    }

    fn sample<const N: usize>(&self, x: f32) -> [f32; N] {
        if !(x > -1. && x < self.columns as f32) {
            return [0.; N];
        }
        let left = (x + 1.) as i32 - 1;
        let right = x - left as f32;
        let read = |pixel: &[u8; 4], i: usize| f32::from(pixel[4 - N + i]);
        if right == 0. && self.below == 0. {
            return self.first.get(left as usize).map_or([0.; N], |p| from_fn(|i| read(p, i) * self.above));
        }
        let mut color = [0.; N];
        for (row, weight) in [(self.first, self.above), (self.second, self.below)] {
            for (column, share) in [(left, (1. - right) * weight), (left + 1, right * weight)] {
                if let Some(pixel) = row.get(column as usize) {
                    for (i, sum) in color.iter_mut().enumerate() {
                        *sum += read(pixel, i) * share;
                    }
                }
            }
        }
        color
    }
}

impl Content<'_> {
    fn scatter_row(&self, y: f32) -> Option<ScatterRow<'_>> {
        if !(y > -1. && y < self.rows as f32) {
            return None;
        }
        let top = (y + 1.) as i32 - 1;
        let bottom = y - top as f32;
        let row = |i: i32| {
            if i < 0 || i as usize >= self.rows {
                return &self.pixels[..0];
            }
            let start = i as usize * self.columns;
            &self.pixels[start..start + self.columns]
        };
        Some(ScatterRow { first: row(top), second: row(top + 1), columns: self.columns, above: (1. - bottom) / 255., below: bottom / 255. })
    }


    fn texel(&self, x: i32, y: i32) -> Color {
        let inside = x >= 0 && y >= 0 && (x as usize) < self.columns;
        let pixel = if inside { self.pixels.get(y as usize * self.columns + x as usize) } else { None };
        pixel.map_or(CLEAR, |pixel| pixel.map(f32::from))
    }

    #[inline(always)]
    pub fn pixel(&self, x: usize, y: usize) -> Color {
        if x < self.columns && y < self.rows {
            let [r, g, b, a] = self.pixels[y * self.columns + x];
            [U8_NORM[usize::from(r)], U8_NORM[usize::from(g)], U8_NORM[usize::from(b)], U8_NORM[usize::from(a)]]
        } else {
            CLEAR
        }
    }

    #[inline(always)]
    pub fn sample(&self, position: [f32; 2]) -> Color {
        let x = position[0] * self.density[0] + self.origin[0] - 0.5;
        let y = position[1] * self.density[1] + self.origin[1] - 0.5;
        if !(x > -1. && y > -1. && x < self.columns as f32 && y < self.rows as f32) {
            return CLEAR;
        }
        let left = (x + 1.) as i32 - 1;
        let top = (y + 1.) as i32 - 1;
        let right = x - left as f32;
        let bottom = y - top as f32;
        let above = (1. - bottom) / 255.;
        let below = bottom / 255.;
        let w00 = (1. - right) * above;
        let w10 = right * above;
        let w01 = (1. - right) * below;
        let w11 = right * below;
        if left >= 0 && left + 1 < self.columns as i32 && top >= 0 && top + 1 < self.rows as i32 {
            let r0 = top as usize * self.columns + left as usize;
            let r1 = r0 + self.columns;
            let p00 = self.pixels[r0];
            let p10 = self.pixels[r0 + 1];
            let p01 = self.pixels[r1];
            let p11 = self.pixels[r1 + 1];
            return [
                (((f32::from(p00[0]) * w00) + f32::from(p10[0]) * w10) + f32::from(p01[0]) * w01) + f32::from(p11[0]) * w11,
                (((f32::from(p00[1]) * w00) + f32::from(p10[1]) * w10) + f32::from(p01[1]) * w01) + f32::from(p11[1]) * w11,
                (((f32::from(p00[2]) * w00) + f32::from(p10[2]) * w10) + f32::from(p01[2]) * w01) + f32::from(p11[2]) * w11,
                (((f32::from(p00[3]) * w00) + f32::from(p10[3]) * w10) + f32::from(p01[3]) * w01) + f32::from(p11[3]) * w11,
            ];
        }
        let mut color = CLEAR;
        for (pixel, share) in [
            (self.texel(left, top), w00),
            (self.texel(left + 1, top), w10),
            (self.texel(left, top + 1), w01),
            (self.texel(left + 1, top + 1), w11),
        ] {
            for (sum, v) in color.iter_mut().zip(pixel) {
                *sum += v * share;
            }
        }
        color
    }

    fn covered(&self) -> [Range<i32>; 2] {
        let [mut left, mut top, mut right, mut bottom] = [i32::MAX, i32::MAX, 0, 0];
        for (y, row) in self.pixels.chunks_exact(self.columns).enumerate() {
            let shown = |pixel: &[u8; 4]| pixel[3] > 0;
            if let Some(first) = row.iter().position(shown) {
                let last = row.iter().rposition(shown).unwrap_or(first);
                (left, right) = (left.min(first as i32), right.max(last as i32 + 1));
                (top, bottom) = (top.min(y as i32), y as i32 + 1);
            }
        }
        [left..right, top..bottom]
    }

    fn each(&self, color: impl Fn([f32; 2], Color) -> Color) -> Vec<u8> {
        self.map_pixels(|position, pixel| {
            let c = [
                U8_NORM[usize::from(pixel[0])],
                U8_NORM[usize::from(pixel[1])],
                U8_NORM[usize::from(pixel[2])],
                U8_NORM[usize::from(pixel[3])],
            ];
            color(position, c).map(|v| (v * 255. + 0.5) as u8)
        })
    }

    fn map_pixels(&self, color: impl Fn([f32; 2], [u8; 4]) -> [u8; 4]) -> Vec<u8> {
        let point = |index: usize, axis: usize| (index as f32 + 0.5 - self.origin[axis]) / self.density[axis];
        let mut out = vec![0; self.pixels.len() * 4];
        let rows = out.as_chunks_mut::<4>().0.chunks_exact_mut(self.columns);
        for (y, (out, row)) in rows.zip(self.pixels.chunks_exact(self.columns)).enumerate() {
            let py = point(y, 1);
            for (x, (out, pixel)) in out.iter_mut().zip(row).enumerate() {
                let [r, g, b, a] = color([point(x, 0), py], *pixel);
                *out = [r.min(a), g.min(a), b.min(a), a];
            }
        }
        out
    }
}

impl BuiltinShade<'_> {
    fn number(&self, index: usize, fallback: f32) -> f32 {
        number(self.arguments[index][0], fallback)
    }

    fn tick(&self) -> f32 {
        (self.time * 24.).floor()
    }

    pub fn draw_base(&self, content: &Content<'_>) -> Option<Vec<u8>> {
        let usable = content.columns > 0 && content.pixels.len() == content.columns * content.rows;
        if !usable || !content.density.iter().chain(&self.size).all(|v| v.is_finite() && *v > 0.) || !content.origin.iter().all(|v| v.is_finite()) {
            return None;
        }
        Some(match self.kind {
            Builtin::Grayscale => self.grayscale(content),
            Builtin::Tint => self.tint(content),
            Builtin::Shimmer => self.shimmer(content),
            Builtin::Noise => self.noise(content),
            Builtin::Wave if content.pixels.len() == 1 => self.wave_pixel(content),
            Builtin::Wave if content.rows >= 2 => self.wave_columns(content),
            Builtin::Wave => {
                let (height, length, speed) = (self.number(0, 4.), self.number(1, 40.), self.number(2, 2.));
                content.each(|[x, y], _| content.sample([x, y + (x / length * TAU + self.time * speed).sin() * height]))
            }
            Builtin::Ripple => self.ripple(content),
            Builtin::Pixellate if content.pixels.len() == 1 => {
                let cell = self.number(0, 6.);
                let position = from_fn(|axis| (0.5 - content.origin[axis]) / content.density[axis]);
                let [r, g, b, a] = content.sample(position.map(|v| (floor(v / cell) + 0.5) * cell)).map(|v| (v * 255. + 0.5) as u8);
                vec![r.min(a), g.min(a), b.min(a), a]
            }
            Builtin::Pixellate => {
                let cell = self.number(0, 6.);
                if content.columns >= 4 && content.rows >= 4 && cell.is_finite() && cell > 0.
                    && content.density.iter().all(|density| cell * density >= 3.)
                {
                    Self::pixellate_blocks(content, cell)
                } else {
                    content.each(|position, _| content.sample(position.map(|v| (floor(v / cell) + 0.5) * cell)))
                }
            }
            Builtin::Mosaic => self.mosaic(content),
            Builtin::Glow => self.glow(content),
            Builtin::Identity => content.pixels.as_flattened().to_vec(),
            Builtin::Scatter => self.scatter(content),
        })
    }

    pub fn draw(&self, content: &Content<'_>) -> Option<Vec<u8>> {
        let shaded = self.draw_base(content)?;
        let passes = passes::read(self.passes);
        if passes.is_empty() {
            return Some(shaded);
        }
        Some(passes::draw(shaded.as_chunks().0, content.columns, content.origin, content.density, self.size, &passes))
    }

    fn grayscale(&self, content: &Content<'_>) -> Vec<u8> {
        const PART: f32 = 1.0 / 255.0;
        const COARSE: f32 = f32::from_bits(PART.to_bits() & !0xff);
        const FINE: f32 = (1.0 / 255.0 - COARSE as f64) as f32;
        const SHIFT: u32 = 22;
        const SCALE: f64 = (1u32 << SHIFT) as f64;
        const HALF: i32 = 1 << (SHIFT - 1);
        const MASK: u32 = (1 << SHIFT) - 1;
        const GUARD: u32 = 1024;
        const GUARD_LO: u32 = (HALF as u32) - GUARD;
        const GUARD_SPAN: u32 = GUARD * 2 + 1;
        let norm = |v: u8| {
            let f = f32::from(v);
            f * COARSE + f * FINE
        };
        let amount = self.arguments[0][0].clamp(0., 1.);
        let exact = |rb: u8, gb: u8, bb: u8, ab: u8| {
            let r = norm(rb);
            let g = norm(gb);
            let b = norm(bb);
            let gray = r * GRAY[0] + g * GRAY[1] + b * GRAY[2];
            let or = ((r + (gray - r) * amount) * 255. + 0.5) as u8;
            let og = ((g + (gray - g) * amount) * 255. + 0.5) as u8;
            let ob = ((b + (gray - b) * amount) * 255. + 0.5) as u8;
            [or.min(ab), og.min(ab), ob.min(ab), ab]
        };
        let mut out = vec![0u8; content.pixels.len() * 4];
        let dst = out.as_chunks_mut::<4>().0;
        let n_workers = par_workers(content.pixels.len().saturating_mul(4), content.rows, 500_000, 350_000).min(6);
        let band = strip_rows(content.rows, n_workers);
        let cols = content.columns;
        if amount == 0. {
            par_strips(
                dst.chunks_mut(band * cols).zip(content.pixels.chunks(band * cols)),
                n_workers,
                |(out_chunk, src_chunk)| {
                    for (pixel, &[rb, gb, bb, ab]) in out_chunk.iter_mut().zip(src_chunk) {
                        *pixel = [rb.min(ab), gb.min(ab), bb.min(ab), ab];
                    }
                },
            );
            return out;
        }
        if amount.is_nan() {
            par_strips(
                dst.chunks_mut(band * cols).zip(content.pixels.chunks(band * cols)),
                n_workers,
                |(out_chunk, src_chunk)| {
                    for (pixel, &[_, _, _, ab]) in out_chunk.iter_mut().zip(src_chunk) {
                        *pixel = [0, 0, 0, ab];
                    }
                },
            );
            return out;
        }
        let tables = (content.pixels.len() >= 1024).then(|| {
            let a64 = f64::from(amount);
            let build = |w: f32| -> [i32; 256] {
                let factor = f64::from(w) * a64 * SCALE;
                from_fn(|i| (i as f64 * factor).round() as i32)
            };
            ([build(GRAY[0]), build(GRAY[1]), build(GRAY[2])], ((1.0 - a64) * SCALE).round() as i32)
        });
        let Some(([r_tab, g_tab, b_tab], keep_i)) = tables else {
            par_strips(
                dst.chunks_mut(band * cols).zip(content.pixels.chunks(band * cols)),
                n_workers,
                |(out_chunk, src_chunk)| {
                    for (pixel, &[rb, gb, bb, ab]) in out_chunk.iter_mut().zip(src_chunk) {
                        *pixel = exact(rb, gb, bb, ab);
                    }
                },
            );
            return out;
        };
        if amount == 1. {
            let full_slice = |out_slice: &mut [[u8; 4]], src_slice: &[[u8; 4]]| {
                for (pixel, &[rb, gb, bb, ab]) in out_slice.iter_mut().zip(src_slice) {
                    let ga = r_tab[usize::from(rb)] + g_tab[usize::from(gb)] + b_tab[usize::from(bb)];
                    if (ga as u32 & MASK).wrapping_sub(GUARD_LO) >= GUARD_SPAN {
                        let c = (((ga + HALF) >> SHIFT) as u8).min(ab);
                        *pixel = [c, c, c, ab];
                    } else {
                        *pixel = exact(rb, gb, bb, ab);
                    }
                }
            };
            par_strips(
                dst.chunks_mut(band * cols).zip(content.pixels.chunks(band * cols)),
                n_workers,
                |(out_chunk, src_chunk)| {
                    let (out_blocks, out_rest) = out_chunk.as_chunks_mut::<16>();
                    let (src_blocks, src_rest) = src_chunk.as_chunks::<16>();
                    for (out_block, src_block) in out_blocks.iter_mut().zip(src_blocks) {
                        let a0 = src_block[0][3];
                        if a0 == 0 && src_block.iter().all(|p| p[3] == 0) {
                            continue;
                        }
                        if a0 == 255 && src_block.iter().all(|p| p[3] == 255) {
                            for (pixel, &[rb, gb, bb, _]) in out_block.iter_mut().zip(src_block) {
                                let ga = r_tab[usize::from(rb)] + g_tab[usize::from(gb)] + b_tab[usize::from(bb)];
                                if (ga as u32 & MASK).wrapping_sub(GUARD_LO) >= GUARD_SPAN {
                                    let c = ((ga + HALF) >> SHIFT) as u8;
                                    *pixel = [c, c, c, 255];
                                } else {
                                    *pixel = exact(rb, gb, bb, 255);
                                }
                            }
                        } else {
                            full_slice(out_block, src_block);
                        }
                    }
                    if !src_rest.is_empty() {
                        full_slice(out_rest, src_rest);
                    }
                },
            );
            return out;
        }
        let mixed_slice = |out_slice: &mut [[u8; 4]], src_slice: &[[u8; 4]]| {
            for (pixel, &[rb, gb, bb, ab]) in out_slice.iter_mut().zip(src_slice) {
                let ga = r_tab[usize::from(rb)] + g_tab[usize::from(gb)] + b_tab[usize::from(bb)];
                let vr = i32::from(rb) * keep_i + ga;
                let vg = i32::from(gb) * keep_i + ga;
                let vb = i32::from(bb) * keep_i + ga;
                let bad = ((vr as u32 & MASK).wrapping_sub(GUARD_LO) < GUARD_SPAN)
                    | ((vg as u32 & MASK).wrapping_sub(GUARD_LO) < GUARD_SPAN)
                    | ((vb as u32 & MASK).wrapping_sub(GUARD_LO) < GUARD_SPAN);
                if !bad {
                    let or = ((vr + HALF) >> SHIFT) as u8;
                    let og = ((vg + HALF) >> SHIFT) as u8;
                    let ob = ((vb + HALF) >> SHIFT) as u8;
                    *pixel = [or.min(ab), og.min(ab), ob.min(ab), ab];
                } else {
                    *pixel = exact(rb, gb, bb, ab);
                }
            }
        };
        par_strips(
            dst.chunks_mut(band * cols).zip(content.pixels.chunks(band * cols)),
            n_workers,
            |(out_chunk, src_chunk)| {
                let (out_blocks, out_rest) = out_chunk.as_chunks_mut::<16>();
                let (src_blocks, src_rest) = src_chunk.as_chunks::<16>();
                for (out_block, src_block) in out_blocks.iter_mut().zip(src_blocks) {
                    let a0 = src_block[0][3];
                    if a0 == 0 && src_block.iter().all(|p| p[3] == 0) {
                        continue;
                    }
                    if a0 == 255 && src_block.iter().all(|p| p[3] == 255) {
                        for (pixel, &[rb, gb, bb, _]) in out_block.iter_mut().zip(src_block) {
                            let ga = r_tab[usize::from(rb)] + g_tab[usize::from(gb)] + b_tab[usize::from(bb)];
                            let vr = i32::from(rb) * keep_i + ga;
                            let vg = i32::from(gb) * keep_i + ga;
                            let vb = i32::from(bb) * keep_i + ga;
                            let bad = ((vr as u32 & MASK).wrapping_sub(GUARD_LO) < GUARD_SPAN)
                                | ((vg as u32 & MASK).wrapping_sub(GUARD_LO) < GUARD_SPAN)
                                | ((vb as u32 & MASK).wrapping_sub(GUARD_LO) < GUARD_SPAN);
                            if !bad {
                                *pixel = [
                                    ((vr + HALF) >> SHIFT) as u8,
                                    ((vg + HALF) >> SHIFT) as u8,
                                    ((vb + HALF) >> SHIFT) as u8,
                                    255,
                                ];
                            } else {
                                *pixel = exact(rb, gb, bb, 255);
                            }
                        }
                    } else {
                        mixed_slice(out_block, src_block);
                    }
                }
                if !src_rest.is_empty() {
                    mixed_slice(out_rest, src_rest);
                }
            },
        );
        out
    }

    fn tint(&self, content: &Content<'_>) -> Vec<u8> {
        const PART: f32 = 1.0 / 255.0;
        const COARSE: f32 = f32::from_bits(PART.to_bits() & !0xff);
        const FINE: f32 = (1.0 / 255.0 - COARSE as f64) as f32;
        let norm = |v: u8| {
            let f = f32::from(v);
            f * COARSE + f * FINE
        };
        let ([tr, tg, tb, _], amount) = (premultiplied(self.arguments[0], CLEAR), self.number(1, 1.).clamp(0., 1.));
        let mut out = vec![0u8; content.pixels.len() * 4];
        let dst = out.as_chunks_mut::<4>().0;
        let opaque_lut = (content.pixels.len() >= 1024).then(|| -> [[u8; 256]; 3] {
            let build = |t: f32| -> [u8; 256] {
                let ta = t * U8_NORM[255];
                from_fn(|i| {
                    let c = U8_NORM[i];
                    ((c + (ta - c) * amount) * 255. + 0.5) as u8
                })
            };
            [build(tr), build(tg), build(tb)]
        });
        let tint_slice = |out_slice: &mut [[u8; 4]], src_slice: &[[u8; 4]]| {
            for (pixel, &[rb, gb, bb, ab]) in out_slice.iter_mut().zip(src_slice) {
                let r = norm(rb);
                let g = norm(gb);
                let b = norm(bb);
                let a = norm(ab);
                let or = ((r + (tr * a - r) * amount) * 255. + 0.5) as u8;
                let og = ((g + (tg * a - g) * amount) * 255. + 0.5) as u8;
                let ob = ((b + (tb * a - b) * amount) * 255. + 0.5) as u8;
                *pixel = [or.min(ab), og.min(ab), ob.min(ab), ab];
            }
        };
        let n_workers = par_workers(content.pixels.len().saturating_mul(4), content.rows, 500_000, 350_000).min(6);
        let band = strip_rows(content.rows, n_workers);
        let cols = content.columns;
        par_strips(
            dst.chunks_mut(band * cols).zip(content.pixels.chunks(band * cols)),
            n_workers,
            |(out_chunk, src_chunk)| {
                let Some(ref luts) = opaque_lut else {
                    tint_slice(out_chunk, src_chunk);
                    return;
                };
                let (out_blocks, out_rest) = out_chunk.as_chunks_mut::<16>();
                let (src_blocks, src_rest) = src_chunk.as_chunks::<16>();
                for (out_block, src_block) in out_blocks.iter_mut().zip(src_blocks) {
                    let a0 = src_block[0][3];
                    if a0 == 255 && src_block.iter().all(|p| p[3] == 255) {
                        for (pixel, &[rb, gb, bb, _]) in out_block.iter_mut().zip(src_block) {
                            *pixel = [
                                luts[0][usize::from(rb)],
                                luts[1][usize::from(gb)],
                                luts[2][usize::from(bb)],
                                255,
                            ];
                        }
                    } else if a0 == 0 && src_block.iter().all(|p| p[3] == 0) {
                        continue;
                    } else {
                        tint_slice(out_block, src_block);
                    }
                }
                if !src_rest.is_empty() {
                    tint_slice(out_rest, src_rest);
                }
            },
        );
        out
    }

    fn noise(&self, content: &Content<'_>) -> Vec<u8> {
        let (amount, tick) = (self.number(0, 0.08).clamp(0., 1.), self.tick());
        let cols = content.columns;
        let rows = content.rows;
        let ox = content.origin[0];
        let oy = content.origin[1];
        let dx = content.density[0];
        let dy = content.density[1];
        let safe_skip = amount.is_finite()
            && tick.is_finite()
            && ((0.5 - ox) / dx * dx).is_finite()
            && ((cols as f32 - 0.5 - ox) / dx * dx).is_finite();
        let mut out = vec![0u8; content.pixels.len() * 4];
        let dst = out.as_chunks_mut::<4>().0;
        let n_workers = par_workers(content.pixels.len().saturating_mul(16), rows, 262_144, 400_000).min(10);
        let band = strip_rows(rows, n_workers);
        par_strips(
            dst.chunks_mut(band * cols).zip(content.pixels.chunks(band * cols)).enumerate(),
            n_workers,
            |(bi, (out_chunk, src_chunk))| {
                let y0 = bi * band;
                for (ly, (out_row, src_row)) in out_chunk
                    .chunks_exact_mut(cols)
                    .zip(src_chunk.chunks_exact(cols))
                    .enumerate()
                {
                    let py = ((y0 + ly) as f32 + 0.5 - oy) / dy;
                    let yf = floor(py * dy) + tick;
                    let y_term = yf * 78.233;
                    let row_safe = safe_skip && y_term.is_finite();
                    for (x, (pixel, &[rb, gb, bb, ab])) in out_row.iter_mut().zip(src_row).enumerate() {
                        if ab == 0 && row_safe {
                            *pixel = [0, 0, 0, 0];
                            continue;
                        }
                        let px = (x as f32 + 0.5 - ox) / dx;
                        let xf = floor(px * dx) + tick;
                        let v = (xf * 12.9898 + y_term).sin() * 43_758.547;
                        let rnd = v - floor(v);
                        let a = U8_NORM[usize::from(ab)];
                        let grain = (rnd - 0.5) * amount * a;
                        let or = ((U8_NORM[usize::from(rb)] + grain).max(0.).min(a) * 255. + 0.5) as u8;
                        let og = ((U8_NORM[usize::from(gb)] + grain).max(0.).min(a) * 255. + 0.5) as u8;
                        let ob = ((U8_NORM[usize::from(bb)] + grain).max(0.).min(a) * 255. + 0.5) as u8;
                        let oa = (a * 255. + 0.5) as u8;
                        *pixel = [or.min(oa), og.min(oa), ob.min(oa), oa];
                    }
                }
            },
        );
        out
    }

    fn wave_pixel(&self, content: &Content<'_>) -> Vec<u8> {
        let (height, length, speed) = (self.number(0, 4.), self.number(1, 40.), self.number(2, 2.));
        let [x, y] = from_fn(|axis| (0.5 - content.origin[axis]) / content.density[axis]);
        let y = y + (x / length * TAU + self.time * speed).sin() * height;
        let [r, g, b, a] = content.sample([x, y]).map(|v| (v * 255. + 0.5) as u8);
        vec![r.min(a), g.min(a), b.min(a), a]
    }

    fn wave_columns(&self, content: &Content<'_>) -> Vec<u8> {
        let (height, length, speed) = (self.number(0, 4.), self.number(1, 40.), self.number(2, 2.));
        let cols = content.columns;
        let rows = content.rows;
        let cols_f = cols as f32;
        let rows_f = rows as f32;
        let ox = content.origin[0];
        let oy = content.origin[1];
        let dx = content.density[0];
        let dy_scale = content.density[1];
        let cols_i = cols as i32;
        let rows_i = rows as i32;
        let src_pixels = content.pixels;

        let col_info = |x: usize| {
            let px = (x as f32 + 0.5 - ox) / dx;
            let shift = (px / length * TAU + self.time * speed).sin() * height;
            let sx = px * dx + ox - 0.5;
            if sx > -1. && sx < cols_f {
                let left = (sx + 1.) as i32 - 1;
                let right = sx - left as f32;
                (shift, left, 1. - right, right, true)
            } else {
                (shift, 0, 0., 0., false)
            }
        };
        let mut local = [(0.0f32, 0i32, 0.0f32, 0.0f32, false); 64];
        let heap;
        let columns = if cols <= local.len() {
            let columns = &mut local[..cols];
            for (x, value) in columns.iter_mut().enumerate() {
                *value = col_info(x);
            }
            &*columns
        } else {
            heap = (0..cols).map(col_info).collect::<Vec<_>>();
            &heap
        };

        let sample_exact = |y: usize, &(shift, left, wl, wr, sx_ok): &(f32, i32, f32, f32, bool)| -> [u8; 4] {
            if !sx_ok {
                return [0, 0, 0, 0];
            }
            let py = (y as f32 + 0.5 - oy) / dy_scale;
            let sy = (py + shift) * dy_scale + oy - 0.5;
            if !(sy > -1. && sy < rows_f) {
                return [0, 0, 0, 0];
            }
            let top = (sy + 1.) as i32 - 1;
            let bottom = sy - top as f32;
            let above = (1. - bottom) / 255.;
            let below = bottom / 255.;
            let w00 = wl * above;
            let w10 = wr * above;
            let w01 = wl * below;
            let w11 = wr * below;
            let c = if left >= 0 && left + 1 < cols_i && top >= 0 && top + 1 < rows_i {
                let r0 = top as usize * cols + left as usize;
                let r1 = r0 + cols;
                let p00 = src_pixels[r0];
                let p10 = src_pixels[r0 + 1];
                let p01 = src_pixels[r1];
                let p11 = src_pixels[r1 + 1];
                [
                    (((f32::from(p00[0]) * w00) + f32::from(p10[0]) * w10) + f32::from(p01[0]) * w01) + f32::from(p11[0]) * w11,
                    (((f32::from(p00[1]) * w00) + f32::from(p10[1]) * w10) + f32::from(p01[1]) * w01) + f32::from(p11[1]) * w11,
                    (((f32::from(p00[2]) * w00) + f32::from(p10[2]) * w10) + f32::from(p01[2]) * w01) + f32::from(p11[2]) * w11,
                    (((f32::from(p00[3]) * w00) + f32::from(p10[3]) * w10) + f32::from(p01[3]) * w01) + f32::from(p11[3]) * w11,
                ]
            } else {
                let mut color = CLEAR;
                for (p, share) in [
                    (content.texel(left, top), w00),
                    (content.texel(left + 1, top), w10),
                    (content.texel(left, top + 1), w01),
                    (content.texel(left + 1, top + 1), w11),
                ] {
                    for (sum, v) in color.iter_mut().zip(p) {
                        *sum += v * share;
                    }
                }
                color
            };
            let [r, g, b, a] = c.map(|v| (v * 255. + 0.5) as u8);
            [r.min(a), g.min(a), b.min(a), a]
        };

        const Q_SHIFT: u32 = 22;
        const Q_ONE: u32 = 1 << Q_SHIFT;
        const Q_HALF: u32 = 1 << (Q_SHIFT - 1);
        const Q_MASK: u32 = Q_ONE - 1;
        const Q_SCALE_F: f64 = Q_ONE as f64;
        const STRIP_H: usize = 8;

        let unit_params = ox.is_finite()
            && oy.is_finite()
            && dx.is_finite()
            && dy_scale.is_finite()
            && dx > 0.
            && dy_scale > 0.
            && height.is_finite()
            && length.is_finite()
            && speed.is_finite()
            && self.time.is_finite()
            && rows_f < 8_388_608.0
            && cols_f < 8_388_608.0;

        let mut fast_cols: Vec<(i32, i32, u32, u32)> = Vec::new();
        let mut bad_cols: Vec<usize> = Vec::new();
        let mut min_drow = 0i32;
        let mut max_drow = 0i32;
        let mut q_margin = 0u32;
        let mut use_q22 = false;

        if unit_params && rows >= STRIP_H {
            let pow2_dy = oy == 0.0
                && (dy_scale.to_bits() & 0x007f_ffff) == 0
                && (1e-30..=1e30).contains(&dy_scale);
            let max_y = rows as f64;
            let oy_abs = f64::from(oy.abs());
            let dy64 = f64::from(dy_scale);
            let shift_max = f64::from(height.abs());
            let f32_u = f64::from(f32::EPSILON) * 0.5;
            let sub_eps = 1e-30;
            let (m3, e3) = if pow2_dy && max_y + 0.5 < 8_388_608.0 {
                ((max_y + 0.5) / dy64, 0.0)
            } else {
                let m2 = max_y + 0.5 + oy_abs;
                let e2 = f32_u * (max_y + 0.5) + f32_u * m2 + sub_eps;
                let m3 = (m2 + e2) / dy64;
                (m3, e2 / dy64 + f32_u * m3 + sub_eps)
            };
            let m4 = m3 + e3 + shift_max;
            let e4 = e3 + f32_u * m4 + sub_eps;
            let m5 = (m4 + e4) * dy64;
            let e5 = if pow2_dy {
                e4 * dy64 + sub_eps
            } else {
                e4 * dy64 + f32_u * m5 + sub_eps
            };
            let m6 = m5 + e5 + oy_abs;
            let e6 = if oy == 0.0 { e5 } else { e5 + f32_u * m6 + sub_eps };
            let m7 = m6 + e6 + 0.5;
            let e7 = e6 + f32_u * m7 + sub_eps;
            let err_sy = e7 + f32_u * (m7 + e7 + 1.0) + 1e-12 * m7;
            let err_q_f = ((err_sy + (1.0 / Q_SCALE_F) + 4.0 * f32_u) * Q_SCALE_F).ceil();
            let q_margin_f = 2048.0 + 255.0 * err_q_f;
            if m7 < 8_388_608.0
                && shift_max < 8_388_608.0
                && err_sy < 0.25
                && q_margin_f < (1u32 << 20) as f64
            {
                q_margin = q_margin_f as u32;
                fast_cols.reserve(cols);
                let mut ok = true;
                let max_bad = cols / 4;
                for (x, &(shift, left, wl, wr, sx_ok)) in columns.iter().enumerate() {
                    let shift_px = f64::from(shift) * dy64;
                    let floor_s = shift_px.floor();
                    let frac = shift_px - floor_s;
                    if sx_ok
                        && wl == 1.0
                        && wr == 0.0
                        && left >= 0
                        && left < cols_i
                        && shift.is_finite()
                        && floor_s.abs() < 8_388_608.0
                        && frac > err_sy
                        && frac < 1.0 - err_sy
                    {
                        let d = floor_s as i32;
                        min_drow = min_drow.min(d);
                        max_drow = max_drow.max(d);
                        let w1 = (frac * Q_SCALE_F) as u32;
                        fast_cols.push((left, d, Q_ONE - w1, w1));
                    } else {
                        if bad_cols.len() >= max_bad {
                            ok = false;
                            break;
                        }
                        bad_cols.push(x);
                        fast_cols.push((0, 0, 0, 0));
                    }
                }
                if ok {
                    use_q22 = true;
                }
            }
        }

        let mut out = vec![0u8; content.pixels.len() * 4];
        let dst = out.as_chunks_mut::<4>().0;
        let n_workers = par_workers(content.pixels.len().saturating_mul(20), rows, 262_144, 450_000).min(10);
        let band = strip_rows(rows, n_workers);
        let safe_y0 = (-min_drow).max(0) as usize;
        let safe_y1 = ((rows_i - 1 - max_drow).max(0) as usize).min(rows);
        let q_ma = Q_HALF + q_margin;
        let q_lim = q_margin.saturating_mul(2);

        let q22_strip = |strip: &mut [[u8; 4]], y: usize, h: usize| {
            for (x, &(left, d, w0, w1)) in fast_cols.iter().enumerate() {
                let mut idx = (y as i32 + d) as usize * cols + left as usize;
                let mut prev = src_pixels[idx];
                let mut out_idx = x;
                for k in 0..h {
                    idx += cols;
                    let next = src_pixels[idx];
                    let s0 = u32::from(prev[0]) * w0 + u32::from(next[0]) * w1;
                    let s1 = u32::from(prev[1]) * w0 + u32::from(next[1]) * w1;
                    let s2 = u32::from(prev[2]) * w0 + u32::from(next[2]) * w1;
                    let s3 = u32::from(prev[3]) * w0 + u32::from(next[3]) * w1;
                    let bad = ((s0.wrapping_add(q_ma) & Q_MASK) < q_lim)
                        | ((s1.wrapping_add(q_ma) & Q_MASK) < q_lim)
                        | ((s2.wrapping_add(q_ma) & Q_MASK) < q_lim)
                        | ((s3.wrapping_add(q_ma) & Q_MASK) < q_lim);
                    strip[out_idx] = if !bad {
                        let r = ((s0 + Q_HALF) >> Q_SHIFT) as u8;
                        let g = ((s1 + Q_HALF) >> Q_SHIFT) as u8;
                        let b = ((s2 + Q_HALF) >> Q_SHIFT) as u8;
                        let a = ((s3 + Q_HALF) >> Q_SHIFT) as u8;
                        [r.min(a), g.min(a), b.min(a), a]
                    } else {
                        sample_exact(y + k, &columns[x])
                    };
                    out_idx += cols;
                    prev = next;
                }
            }
            if !bad_cols.is_empty() {
                for &bx in &bad_cols {
                    let info = &columns[bx];
                    for k in 0..h {
                        strip[k * cols + bx] = sample_exact(y + k, info);
                    }
                }
            }
        };

        par_strips(
            dst.chunks_mut(band * cols).enumerate(),
            n_workers,
            |(bi, out_chunk)| {
                let y0 = bi * band;
                let chunk_rows = out_chunk.len() / cols;
                let mut ly = 0usize;
                while ly < chunk_rows {
                    let y = y0 + ly;
                    if use_q22 && y >= safe_y0 && y < safe_y1 {
                        let rem = (chunk_rows - ly).min(safe_y1 - y);
                        let h = rem.min(STRIP_H);
                        q22_strip(&mut out_chunk[ly * cols..(ly + h) * cols], y, h);
                        ly += h;
                        continue;
                    }
                    let row = &mut out_chunk[ly * cols..(ly + 1) * cols];
                    for (pixel, info) in row.iter_mut().zip(columns) {
                        *pixel = sample_exact(y, info);
                    }
                    ly += 1;
                }
            },
        );
        out
    }

    #[inline(never)]
    fn pixellate_blocks(content: &Content<'_>, cell: f32) -> Vec<u8> {
        let center = |v: f32| (floor(v / cell) + 0.5) * cell;
        let at = |index: usize, axis: usize| center((index as f32 + 0.5 - content.origin[axis]) / content.density[axis]);
        let mut out = vec![0; content.pixels.len() * 4];
        let pixels = out.as_chunks_mut::<4>().0;
        let mut previous = None;
        for row in 0..content.rows {
            let y = at(row, 1);
            let start = row * content.columns;
            if previous == Some(y.to_bits()) {
                pixels.copy_within(start - content.columns..start, start);
            } else {
                let line = &mut pixels[start..start + content.columns];
                let mut from = 0;
                while from < line.len() {
                    let x = at(from, 0);
                    let mut to = from + 1;
                    while to < line.len() && at(to, 0).to_bits() == x.to_bits() {
                        to += 1;
                    }
                    let [r, g, b, a] = content.sample([x, y]).map(|v| (v * 255. + 0.5) as u8);
                    line[from..to].fill([r.min(a), g.min(a), b.min(a), a]);
                    from = to;
                }
                previous = Some(y.to_bits());
            }
        }
        out
    }

    fn shimmer(&self, content: &Content<'_>) -> Vec<u8> {
        const SLANT: f32 = 0.3;
        let (light, width, period) = (premultiplied(self.arguments[0], WHITE), self.number(1, 0.35), self.number(2, 1.6));
        let span = (self.size[0] + self.size[1] * SLANT).max(1.);
        let turn = self.time / period;
        let band = (turn - turn.floor()) * (1. + 2. * width) - width;
        const STEP: usize = 16;
        let bounded = width > 0. && light[..3].iter().all(|v| v.is_finite());
        let cols = content.columns;
        let rows_count = content.rows;
        let ox = content.origin[0];
        let oy = content.origin[1];
        let dx = content.density[0];
        let dy = content.density[1];
        let mut out = vec![0; content.pixels.len() * 4];
        let dst = out.as_chunks_mut::<4>().0;
        let n_workers = par_workers(content.pixels.len().saturating_mul(4), rows_count, 500_000, 260_000).min(4);
        let strip = strip_rows(rows_count, n_workers);
        par_strips(
            dst.chunks_mut(strip * cols).zip(content.pixels.chunks(strip * cols)).enumerate(),
            n_workers,
            |(bi, (out_chunk, src_chunk))| {
                let y0 = bi * strip;
                for (ly, (row, source)) in out_chunk
                    .chunks_exact_mut(cols)
                    .zip(src_chunk.chunks_exact(cols))
                    .enumerate()
                {
                    let y = ((y0 + ly) as f32 + 0.5 - oy) / dy;
                    let offset = |x: usize| {
                        let x = (x as f32 + 0.5 - ox) / dx;
                        (x + y * SLANT) / span - band
                    };
                    let (mut start, mut end) = (0, cols);
                    if bounded {
                        while start + STEP <= end && offset(start + STEP - 1) <= -width {
                            start += STEP;
                        }
                        while end >= start + STEP && offset(end - STEP) >= width {
                            end -= STEP;
                        }
                    }
                    for range in [0..start, end..cols] {
                        for (pixel, &[r, g, b, a]) in row[range.clone()].iter_mut().zip(&source[range]) {
                            *pixel = [r.min(a), g.min(a), b.min(a), a];
                        }
                    }
                    for (x, (pixel, &[rb, gb, bb, ab])) in row[start..end].iter_mut().zip(&source[start..end]).enumerate() {
                        let far = (offset(start + x).abs() / width).clamp(0., 1.);
                        let r = f32::from(rb) / 255.;
                        let g = f32::from(gb) / 255.;
                        let b = f32::from(bb) / 255.;
                        let a = f32::from(ab) / 255.;
                        let share = (1. - far * far * (3. - 2. * far)) * 0.6 * a;
                        let or = ((r + light[0] * share).max(0.).min(a) * 255. + 0.5) as u8;
                        let og = ((g + light[1] * share).max(0.).min(a) * 255. + 0.5) as u8;
                        let ob = ((b + light[2] * share).max(0.).min(a) * 255. + 0.5) as u8;
                        let oa = (a * 255. + 0.5) as u8;
                        *pixel = [or.min(oa), og.min(oa), ob.min(oa), oa];
                    }
                }
            },
        );
        out
    }

    fn ripple(&self, content: &Content<'_>) -> Vec<u8> {
        let [x, y, given, _] = self.arguments[0];
        let origin = if given > 0. { [x, y] } else { self.size.map(|v| v / 2.) };
        let (height, frequency, decay) = (self.number(1, 12.), self.number(2, 15.), self.number(3, 8.));
        let (speed, elapsed) = (self.number(4, 1200.), self.time % self.number(5, 1.2));
        let cols = content.columns;
        let rows = content.rows;
        let ox = content.origin[0];
        let oy = content.origin[1];
        let dx = content.density[0];
        let dy = content.density[1];
        let mut out = vec![0u8; content.pixels.len() * 4];
        let dst = out.as_chunks_mut::<4>().0;
        if speed > 0. && elapsed <= 0. && elapsed.is_finite() && speed.is_finite() {
            for (pixel, &[r, g, b, a]) in dst.iter_mut().zip(content.pixels) {
                *pixel = [r.min(a), g.min(a), b.min(a), a];
            }
            return out;
        }
        let max_far_sq = if speed > 0. && elapsed > 0. && (elapsed * speed).is_finite() {
            let safe = (elapsed * speed) * 1.0001 + 1e-4;
            let sq = safe * safe;
            if sq.is_finite() { Some(sq) } else { None }
        } else {
            None
        };
        let n_workers = par_workers(content.pixels.len().saturating_mul(28), rows, 262_144, 600_000).min(10);
        let strip = strip_rows(rows, n_workers);
        par_strips(
            dst.chunks_mut(strip * cols).zip(content.pixels.chunks(strip * cols)).enumerate(),
            n_workers,
            |(bi, (out_chunk, src_chunk))| {
                let y0 = bi * strip;
                for (ly, (out_row, src_row)) in out_chunk
                    .chunks_exact_mut(cols)
                    .zip(src_chunk.chunks_exact(cols))
                    .enumerate()
                {
                    let py = ((y0 + ly) as f32 + 0.5 - oy) / dy;
                    let away_y = py - origin[1];
                    let away_y2 = away_y * away_y;
                    if let Some(limit_sq) = max_far_sq
                        && away_y2 > limit_sq
                    {
                        for (pixel, &[r, g, b, a]) in out_row.iter_mut().zip(src_row) {
                            *pixel = [r.min(a), g.min(a), b.min(a), a];
                        }
                        continue;
                    }
                    for (x, (pixel, &color)) in out_row.iter_mut().zip(src_row).enumerate() {
                        let px = (x as f32 + 0.5 - ox) / dx;
                        let away_x = px - origin[0];
                        let dist2 = away_x * away_x + away_y2;
                        if let Some(limit_sq) = max_far_sq
                            && dist2 > limit_sq
                        {
                            let [r, g, b, a] = color;
                            *pixel = [r.min(a), g.min(a), b.min(a), a];
                            continue;
                        }
                        let far = dist2.sqrt();
                        let t = elapsed - far / speed;
                        if t <= 0. {
                            let [r, g, b, a] = color;
                            *pixel = [r.min(a), g.min(a), b.min(a), a];
                            continue;
                        }
                        let rise = (frequency * t).sin() * (-decay * t).exp();
                        let push = if far > 0. { height * rise / far } else { 0. };
                        let [r, g, b, a] = content.sample([px + away_x * push, py + away_y * push]);
                        let light = 0.3 * rise * a;
                        let [rb, gb, bb, ab] = [r + light, g + light, b + light, a].map(|v| (v * 255. + 0.5) as u8);
                        *pixel = [rb.min(ab), gb.min(ab), bb.min(ab), ab];
                    }
                }
            },
        );
        out
    }

    fn mosaic(&self, content: &Content<'_>) -> Vec<u8> {
        let grid: [f32; 2] = from_fn(|i| self.arguments[0][i].floor().max(1.));
        let (step, coarse, fine) = (self.number(1, 0.08), positive(self.arguments[2][0], 2.), positive(self.arguments[2][1], 4.));
        let cell: [f32; 2] = from_fn(|i| self.size[i] / grid[i]);
        let rows = self.starts.len().checked_div(self.columns).unwrap_or(0);
        let width = content.columns;
        let point = |index: usize, axis: usize| (index as f32 + 0.5 - content.origin[axis]) / content.density[axis];
        let mut out = vec![0; content.pixels.len() * 4];
        let pixels = out.as_chunks_mut::<4>().0;
        let clamp = |[r, g, b, a]: [u8; 4]| [r.min(a), g.min(a), b.min(a), a];
        let reveal = |line: &mut [[u8; 4]], start: usize| {
            for (pixel, &source) in line.iter_mut().zip(&content.pixels[start..]) {
                *pixel = clamp(source);
            }
        };
        let at = |v: f32, i: usize, count: usize| {
            let index = floor(v / cell[i]).max(0.).min(grid[i] - 1.);
            (((index + 0.5) / grid[i] * count as f32) as usize).min(count - 1)
        };
        let stage = self.time / step;
        let mut runs = Vec::new();
        if rows == 0 {
            if stage < 0. {
                return out;
            }
            if stage >= 2. {
                reveal(pixels, 0);
                return out;
            }
            runs.push((0, width, 0));
        } else {
            let mut from = 0;
            let mut column = at(point(0, 0), 0, self.columns);
            for x in 1..width {
                let next = at(point(x, 0), 0, self.columns);
                if next != column {
                    runs.push((from, x, column));
                    from = x;
                    column = next;
                }
            }
            runs.push((from, width, column));
        }
        let center = |v: f32, i: usize, parts: f32| {
            let block = cell[i] / parts;
            let shift = self.arguments[3][i] * block;
            (floor((v - shift) / block) + 0.5) * block + shift
        };
        let mut centers: [Option<Vec<f32>>; 2] = [None, None];
        let mut previous: Option<(usize, [u32; 2])> = None;
        for y in 0..content.rows {
            let py = point(y, 1);
            let row = if rows == 0 { 0 } else { at(py, 1, rows) };
            let cy = [coarse, fine].map(|parts| center(py, 1, parts));
            for &(from, to, column) in &runs {
                let stage = if rows == 0 { stage } else { (self.time - self.starts[row * self.columns + column]) / step };
                if stage < 0. {
                    continue;
                }
                let start = y * width + from;
                let end = y * width + to;
                if stage >= 2. {
                    reveal(&mut pixels[start..end], start);
                    continue;
                }
                let kind = if stage < 1. { 0 } else { 1 };
                if let Some((last, ys)) = previous && last == row && ys[kind] == cy[kind].to_bits() {
                    pixels.copy_within(start - width..end - width, start);
                } else {
                    let xs = centers[kind].get_or_insert_with(|| {
                        let parts = [coarse, fine][kind];
                        (0..width).map(|x| center(point(x, 0), 0, parts)).collect()
                    });
                    let mut offset = start;
                    for span in xs[from..to].chunk_by(|a, b| a.to_bits() == b.to_bits()) {
                        let sample = content.sample([span[0], cy[kind]]).map(|v| (v * 255. + 0.5) as u8);
                        pixels[offset..offset + span.len()].fill(clamp(sample));
                        offset += span.len();
                    }
                }
            }
            previous = Some((row, cy.map(f32::to_bits)));
        }
        out
    }

    fn scatter(&self, content: &Content<'_>) -> Vec<u8> {
        self.scatter_at_rest(content).unwrap_or_else(|| self.scatter_pieces(content))
    }

    fn scatter_at_rest(&self, content: &Content<'_>) -> Option<Vec<u8>> {
        let &[columns, rows, block, ..] = self.starts else { return None };
        let count = columns.max(0.) as u64 * rows.max(0.) as u64;
        let map = [content.columns, content.rows].map(|side| side as f32);
        let covers = |axis: usize, count: f32| {
            count.floor() * block >= self.size[axis]
                && block * content.density[axis] >= 1.
                && content.origin[axis] == 0.
                && (self.size[axis] * content.density[axis] - map[axis]).abs() < 0.5
        };
        let still = self.time <= 0. && block > 0. && (block * 8.).fract() == 0. && (1..=1 << 22).contains(&count) && covers(0, columns) && covers(1, rows);
        if !still || content.pixels.iter().any(|pixel| pixel[3] != u8::MAX) {
            return None;
        }
        let end = |axis: usize| {
            let last = ((map[axis] / (block * content.density[axis])).ceil() - 1.) * block;
            if (last + 0.25 * block) * content.density[axis] - 0.5 < map[axis] { map[axis] as usize } else { (last * content.density[axis]).round() as usize }
        };
        let (right, bottom) = (end(0), end(1));
        let mut shown = content.pixels.as_flattened().to_vec();
        shown[bottom * content.columns * 4..].fill(0);
        if right < content.columns {
            shown.chunks_exact_mut(content.columns * 4).for_each(|row| row[right * 4..].fill(0));
        }
        Some(shown)
    }

    fn scatter_pieces(&self, content: &Content<'_>) -> Vec<u8> {
        #[derive(Clone, Copy)]
        struct ActivePiece {
            origin: [f32; 2],
            center: [f32; 2],
            half: f32,
            alpha: f32,
            glow: f32,
            left: u32,
            right: u32,
            top: u32,
            bottom: u32,
        }

        let &[columns, rows, block, ..] = self.starts else { return vec![0; content.pixels.len() * 4] };
        let (columns, rows) = (columns.max(0.).min(4096. * 4096.) as u32, rows.max(0.).min(4096. * 4096.) as u32);
        let count = columns.saturating_mul(rows);
        if count == 0 || count > 1 << 22 || !(block > 0. && block.is_finite()) {
            return vec![0; content.pixels.len() * 4];
        }
        let given = self.arguments[0][1];
        let salt = if given != 0. { given.max(0.) as u32 } else { columns.wrapping_mul(257).wrapping_add(rows.wrapping_mul(131)) % 60_000 };
        let scatter = Scatter::new(self, [columns, rows], block, salt);
        let pixels = [content.columns as f32, content.rows as f32];
        let covered = content.covered();
        let near = |count: u32, axis: usize| {
            let (side, Range { start, end }) = (block * content.density[axis], &covered[axis]);
            let (before, after) = (*start as f32 - side - 1., *end as f32 + 1.);
            let inside = |index: &u32| (before..after).contains(&(*index as f32 * side + content.origin[axis]));
            let first = (0..count).find(inside).unwrap_or(count);
            first..(first..count).find(|index| !inside(index)).unwrap_or(count)
        };
        let (near_x, near_y) = (near(columns, 0), near(rows, 1));
        let ny_len = near_y.len();
        let nx_len = near_x.len();
        if ny_len == 0 || nx_len == 0 {
            return vec![0; content.pixels.len() * 4];
        }
        let eval_row = |row: u32, out_pieces: &mut Vec<ActivePiece>| {
            for column in near_x.clone() {
                let index = row * columns + column;
                let origin = [column as f32 * block, row as f32 * block];
                let sample = |axis: usize, offset: f32| (origin[axis] + offset * block) * content.density[axis] + content.origin[axis] - 0.5;
                if !content.scatter_row(sample(1, 0.5)).is_some_and(|r| r.covered(sample(0, 0.5))) {
                    let (x0, x1, y0, y1) = (sample(0, 0.25), sample(0, 0.75), sample(1, 0.25), sample(1, 0.75));
                    if x1 <= -1. || x0 >= pixels[0] || y1 <= -1. || y0 >= pixels[1] {
                        continue;
                    }
                    let empty = |y| content.scatter_row(y).is_none_or(|r| r.sample::<1>(x0)[0] <= 0. && r.sample::<1>(x1)[0] <= 0.);
                    if empty(y0) && empty(y1) {
                        continue;
                    }
                }
                let Some(piece) = scatter.piece(index, origin) else { continue };
                let half = block * piece.scale * 0.5;
                if half.is_nan() || half <= 0. || piece.alpha <= 0. {
                    continue;
                }
                let span = |axis: usize| {
                    let edge = |v: f32| (v * content.density[axis] + content.origin[axis]).round().clamp(0., pixels[axis]);
                    let (from, to) = (edge(piece.center[axis] - half), edge(piece.center[axis] + half));
                    (from as u32, (to.max(from + 1.)).min(pixels[axis]) as u32)
                };
                let ((left, right), (top, bottom)) = (span(0), span(1));
                if left == right || top == bottom {
                    continue;
                }
                out_pieces.push(ActivePiece {
                    origin,
                    center: piece.center,
                    half,
                    alpha: piece.alpha,
                    glow: piece.glow,
                    left,
                    right,
                    top,
                    bottom,
                });
            }
        };
        let p_workers = par_workers(nx_len.saturating_mul(ny_len).saturating_mul(48), ny_len, 200_000, 80_000).min(8);
        let pieces: Vec<ActivePiece> = if p_workers < 2 {
            let mut list = Vec::new();
            for row in near_y {
                eval_row(row, &mut list);
            }
            list
        } else {
            let chunk_rows = (ny_len / (p_workers * 2)).clamp(2, 16);
            let n_chunks = ny_len.div_ceil(chunk_rows);
            let mut buckets: Vec<Vec<ActivePiece>> = vec![Vec::new(); n_chunks];
            let y_base = near_y.start;
            let y_end = near_y.end;
            par_strips(buckets.iter_mut().enumerate(), p_workers, |(ci, bucket)| {
                let r0 = y_base + (ci * chunk_rows) as u32;
                let r1 = (r0 + chunk_rows as u32).min(y_end);
                for row in r0..r1 {
                    eval_row(row, bucket);
                }
            });
            let total: usize = buckets.iter().map(Vec::len).sum();
            let mut flat = Vec::with_capacity(total);
            for bucket in buckets {
                flat.extend(bucket);
            }
            flat
        };
        if pieces.is_empty() {
            return vec![0; content.pixels.len() * 4];
        }
        const BAND_H: usize = 8;
        let n_bands = content.rows.div_ceil(BAND_H);
        let mut counts = vec![0usize; n_bands];
        for p in &pieces {
            let b0 = p.top as usize / BAND_H;
            let b1 = (p.bottom as usize - 1) / BAND_H;
            for c in &mut counts[b0..=b1] {
                *c += 1;
            }
        }
        let mut offsets = vec![0usize; n_bands + 1];
        for b in 0..n_bands {
            offsets[b + 1] = offsets[b] + counts[b];
        }
        let mut cursor = offsets[..n_bands].to_vec();
        let mut band_pieces = vec![0u32; offsets[n_bands]];
        for (pi, p) in pieces.iter().enumerate() {
            let b0 = p.top as usize / BAND_H;
            let b1 = (p.bottom as usize - 1) / BAND_H;
            for cur in &mut cursor[b0..=b1] {
                band_pieces[*cur] = pi as u32;
                *cur += 1;
            }
        }
        let cols = content.columns;
        let mut out = vec![0u8; content.pixels.len() * 4];
        let total_piece_area: usize = pieces
            .iter()
            .map(|p| (p.right - p.left) as usize * (p.bottom - p.top) as usize)
            .sum();
        let r_workers = par_workers(total_piece_area.saturating_mul(16), n_bands, 200_000, 150_000).min(8);
        par_strips_with(
            out.as_chunks_mut::<4>().0.chunks_mut(BAND_H * cols).enumerate(),
            r_workers,
            || (vec![CLEAR; BAND_H * cols], vec![0.0f32; cols]),
            |(band_sum, horizontal), (bi, out_chunk)| {
                let list = &band_pieces[offsets[bi]..offsets[bi + 1]];
                if list.is_empty() {
                    return;
                }
                let y_start = bi * BAND_H;
                let band_rows = out_chunk.len() / cols;
                let y_end = y_start + band_rows;
                let sum = &mut band_sum[..band_rows * cols];
                sum.fill(CLEAR);
                for &pi in list {
                    let p = &pieces[pi as usize];
                    let left = p.left as usize;
                    let right = p.right as usize;
                    let top = (p.top as usize).max(y_start);
                    let bottom = (p.bottom as usize).min(y_end);
                    let sample_at = |axis: usize, offset: f32| {
                        (p.origin[axis] + offset * block) * content.density[axis] + content.origin[axis] - 0.5
                    };
                    let source = |axis: usize, pixel: usize| {
                        let point = (pixel as f32 + 0.5 - content.origin[axis]) / content.density[axis];
                        sample_at(axis, ((point - p.center[axis] + p.half) / (2. * p.half)).clamp(0., 1.))
                    };
                    let h_slice = &mut horizontal[left..right];
                    for (i, value) in h_slice.iter_mut().enumerate() {
                        *value = source(0, left + i);
                    }
                    let plain = p.alpha == 1. && p.glow == 0.;
                    for y in top..bottom {
                        let Some(row) = content.scatter_row(source(1, y)) else { continue };
                        let start = (y - y_start) * cols + left;
                        for (under, &x) in sum[start..].iter_mut().zip(h_slice.iter()) {
                            let mut color = row.sample::<4>(x);
                            let alpha = color[3];
                            if plain {
                                if color == CLEAR {
                                    continue;
                                }
                                for v in &mut color[..3] {
                                    *v = v.min(alpha);
                                }
                                if alpha == 1. || *under == CLEAR {
                                    *under = color;
                                    continue;
                                }
                            } else {
                                let glow = p.glow * alpha;
                                color = from_fn(|i| if i < 3 { (color[i] + glow).min(alpha) * p.alpha } else { alpha * p.alpha });
                            }
                            *under = from_fn(|i| color[i] + under[i] * (1. - color[3]));
                        }
                    }
                }
                for (pixel, color) in out_chunk.iter_mut().zip(sum.iter()) {
                    if color[3] == 0. {
                        continue;
                    }
                    let [r, g, b, a] = color.map(|v| (v.clamp(0., 1.) * 255. + 0.5) as u8);
                    *pixel = [r.min(a), g.min(a), b.min(a), a];
                }
            },
        );
        out
    }

    fn glow(&self, content: &Content<'_>) -> Vec<u8> {
        #[derive(Clone, Copy)]
        struct RayTap {
            dx: isize,
            dy: isize,
            w00: f32,
            w10: f32,
            w01: f32,
            w11: f32,
        }
        let (light, radius, strength) = (premultiplied(self.arguments[0], WHITE), self.number(1, 6.).clamp(1., 24.), self.number(2, 0.8).clamp(0., 2.));
        let mut rays = Vec::with_capacity(RINGS * RAYS);
        let mut total = 0.;
        let mut min_dy = isize::MAX;
        let mut max_dy = isize::MIN;
        for ring in 1..=RINGS {
            let (reach, weight) = (radius * ring as f32 / RINGS as f32, 1. - (ring - 1) as f32 * 0.3);
            for ray in 0..RAYS {
                let (sin, cos) = ((ray as f32 + ring as f32 * 0.5) * TAU / RAYS as f32).sin_cos();
                let (x, y) = (cos * reach * content.density[0], sin * reach * content.density[1]);
                let (left, top) = (floor(x), floor(y));
                let (across, down) = (x - left, y - top);
                let w00 = (1. - across) * (1. - down) * weight;
                let w10 = across * (1. - down) * weight;
                let w01 = (1. - across) * down * weight;
                let w11 = across * down * weight;
                let dy = top as isize;
                if w00 != 0. || w10 != 0. {
                    min_dy = min_dy.min(dy);
                    max_dy = max_dy.max(dy);
                }
                if w01 != 0. || w11 != 0. {
                    min_dy = min_dy.min(dy + 1);
                    max_dy = max_dy.max(dy + 1);
                }
                rays.push(RayTap { dx: left as isize, dy, w00, w10, w01, w11 });
                total += weight;
            }
        }
        let cols = content.columns;
        let rows = content.rows;
        let mut spans: Vec<Option<(isize, usize, usize)>> = Vec::with_capacity(rows);
        let mut total_alpha_len = 0usize;
        let mut min_y = rows;
        let mut max_y = 0usize;
        for (y, row) in content.pixels.chunks_exact(cols).enumerate() {
            if let Some(first) = row.iter().position(|p| p[3] != 0) {
                let last = row.iter().rposition(|p| p[3] != 0).unwrap_or(first);
                let len = last - first + 1;
                spans.push(Some((first as isize, total_alpha_len, len)));
                total_alpha_len += len;
                min_y = min_y.min(y);
                max_y = max_y.max(y);
            } else {
                spans.push(None);
            }
        }
        let mut out = vec![0u8; content.pixels.len() * 4];
        if total_alpha_len == 0 {
            return out;
        }
        let mut alphas = Vec::with_capacity(total_alpha_len);
        for (row, span) in content.pixels.chunks_exact(cols).zip(&spans) {
            if let Some((first, _, len)) = *span {
                let start = first as usize;
                alphas.extend(row[start..start + len].iter().map(|p| f32::from(p[3])));
            }
        }
        let active_y0 = (min_y as isize - max_dy).max(0) as usize;
        let active_y1 = ((max_y as isize - min_dy + 1).max(0) as usize).min(rows);
        let active_rows = active_y1.saturating_sub(active_y0);
        let avg_span = total_alpha_len / (max_y - min_y + 1).max(1);
        let work = active_rows.saturating_mul(avg_span.max(1)).saturating_mul(RINGS * RAYS * 4);
        let n_workers = par_workers(work, active_rows, 500_000, 1_000_000).min(10);
        let band = strip_rows(rows, n_workers);
        let dst = out.as_chunks_mut::<4>().0;
        let apply_one = |near: &mut [f32], dx: isize, w: f32, first: isize, source: &[f32]| -> bool {
            if w == 0. {
                return false;
            }
            let offset = first - dx;
            let Some(target) = near.get_mut(offset.max(0) as usize..) else { return false };
            let Some(src) = source.get((-offset).max(0) as usize..) else { return false };
            if target.is_empty() || src.is_empty() {
                return false;
            }
            for (sum, &alpha) in target.iter_mut().zip(src) {
                *sum += alpha * w;
            }
            true
        };
        let apply_pair = |near: &mut [f32], dx: isize, w0: f32, w1: f32, first: isize, source: &[f32]| -> bool {
            if w0 == 0. {
                return apply_one(near, dx + 1, w1, first, source);
            }
            if w1 == 0. {
                return apply_one(near, dx, w0, first, source);
            }
            let len = source.len();
            let off0 = first - dx;
            let off1 = off0 - 1;
            let s0_lo = (-off0).max(0) as usize;
            let s1_lo = (-off1).max(0) as usize;
            let t0_lo = off0.max(0) as usize;
            let t1_lo = off1.max(0) as usize;
            let n0 = cols.saturating_sub(t0_lo).min(len.saturating_sub(s0_lo));
            let n1 = cols.saturating_sub(t1_lo).min(len.saturating_sub(s1_lo));
            if n0 == 0 && n1 == 0 {
                return false;
            }
            let t0_hi = t0_lo + n0;
            let t1_hi = t1_lo + n1;
            let c_lo = t0_lo.max(t1_lo);
            let c_hi = t0_hi.min(t1_hi);
            if t1_lo < c_lo && t1_lo < t1_hi {
                near[t1_lo] += source[s1_lo] * w1;
            }
            if c_lo < c_hi {
                let count = c_hi - c_lo;
                let s0 = &source[s0_lo + (c_lo - t0_lo)..s0_lo + (c_lo - t0_lo) + count];
                let s1 = &source[s1_lo + (c_lo - t1_lo)..s1_lo + (c_lo - t1_lo) + count];
                for ((sum, &a0), &a1) in near[c_lo..c_hi].iter_mut().zip(s0).zip(s1) {
                    *sum += a0 * w0;
                    *sum += a1 * w1;
                }
            }
            if c_hi < t0_hi {
                let idx = t0_hi - 1;
                near[idx] += source[s0_lo + (idx - t0_lo)] * w0;
            }
            true
        };
        par_strips_with(
            dst.chunks_mut(band * cols).zip(content.pixels.chunks(band * cols)).enumerate(),
            n_workers,
            || vec![0.0f32; cols],
            |near, (bi, (out_chunk, src_chunk))| {
                let y0 = bi * band;
                for (ly, (out_row, src_row)) in out_chunk
                    .chunks_exact_mut(cols)
                    .zip(src_chunk.chunks_exact(cols))
                    .enumerate()
                {
                    let y = y0 + ly;
                    if y < active_y0 || y >= active_y1 {
                        for (dst_p, &[r, g, b, a]) in out_row.iter_mut().zip(src_row) {
                            *dst_p = [r.min(a), g.min(a), b.min(a), a];
                        }
                        continue;
                    }
                    near.fill(0.);
                    let mut touched = false;
                    for &ray in &rays {
                        let s0 = y.checked_add_signed(ray.dy).filter(|f| *f < rows).and_then(|f| spans[f]);
                        let s1 = y.checked_add_signed(ray.dy + 1).filter(|f| *f < rows).and_then(|f| spans[f]);
                        if let (Some((f0, off0, len0)), Some((f1, off1, len1))) = (s0, s1)
                            && f0 == f1
                            && len0 == len1
                            && ray.w00 != 0.
                            && ray.w10 != 0.
                            && ray.w01 != 0.
                            && ray.w11 != 0.
                        {
                            let r0 = &alphas[off0..off0 + len0];
                            let r1 = &alphas[off1..off1 + len1];
                            let o0 = f0 - ray.dx;
                            let o1 = o0 - 1;
                            let s0_lo = (-o0).max(0) as usize;
                            let s1_lo = (-o1).max(0) as usize;
                            let t0_lo = o0.max(0) as usize;
                            let t1_lo = o1.max(0) as usize;
                            let n0 = cols.saturating_sub(t0_lo).min(len0.saturating_sub(s0_lo));
                            let n1 = cols.saturating_sub(t1_lo).min(len0.saturating_sub(s1_lo));
                            if n0 > 0 || n1 > 0 {
                                touched = true;
                                let t0_hi = t0_lo + n0;
                                let t1_hi = t1_lo + n1;
                                let c_lo = t0_lo.max(t1_lo);
                                let c_hi = t0_hi.min(t1_hi);
                                if t1_lo < c_lo && t1_lo < t1_hi {
                                    near[t1_lo] += r0[s1_lo] * ray.w10;
                                    near[t1_lo] += r1[s1_lo] * ray.w11;
                                }
                                if c_lo < c_hi {
                                    let cnt = c_hi - c_lo;
                                    let b0 = s0_lo + (c_lo - t0_lo);
                                    let b1 = s1_lo + (c_lo - t1_lo);
                                    let a00 = &r0[b0..b0 + cnt];
                                    let a10 = &r0[b1..b1 + cnt];
                                    let a01 = &r1[b0..b0 + cnt];
                                    let a11 = &r1[b1..b1 + cnt];
                                    for ((((sum, &v00), &v10), &v01), &v11) in
                                        near[c_lo..c_hi].iter_mut().zip(a00).zip(a10).zip(a01).zip(a11)
                                    {
                                        *sum += v00 * ray.w00;
                                        *sum += v10 * ray.w10;
                                        *sum += v01 * ray.w01;
                                        *sum += v11 * ray.w11;
                                    }
                                }
                                if c_hi < t0_hi {
                                    let idx = t0_hi - 1;
                                    let si = s0_lo + (idx - t0_lo);
                                    near[idx] += r0[si] * ray.w00;
                                    near[idx] += r1[si] * ray.w01;
                                }
                            }
                            continue;
                        }
                        if let Some((f0, off0, len0)) = s0 {
                            touched |= apply_pair(near, ray.dx, ray.w00, ray.w10, f0, &alphas[off0..off0 + len0]);
                        }
                        if let Some((f1, off1, len1)) = s1 {
                            touched |= apply_pair(near, ray.dx, ray.w01, ray.w11, f1, &alphas[off1..off1 + len1]);
                        }
                    }
                    if !touched {
                        for (dst_p, &[r, g, b, a]) in out_row.iter_mut().zip(src_row) {
                            *dst_p = [r.min(a), g.min(a), b.min(a), a];
                        }
                        continue;
                    }
                    for (dst_p, (pixel, &n)) in out_row.iter_mut().zip(src_row.iter().zip(near.iter())) {
                        let halo = (n / total * strength * 1.5).min(255.) * (1. - f32::from(pixel[3]) / 255.);
                        let r = (f32::from(pixel[0]) + light[0] * halo + 0.5) as u8;
                        let g = (f32::from(pixel[1]) + light[1] * halo + 0.5) as u8;
                        let b = (f32::from(pixel[2]) + light[2] * halo + 0.5) as u8;
                        let a = (f32::from(pixel[3]) + light[3] * halo + 0.5) as u8;
                        *dst_p = [r.min(a), g.min(a), b.min(a), a];
                    }
                }
            },
        );
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED: [u8; 4] = [200, 0, 0, 255];
    const BLUE: [u8; 4] = [0, 0, 200, 255];
    const EMPTY: [u8; 4] = [0; 4];

    fn arguments(given: &[[f32; 4]]) -> Arguments {
        from_fn(|i| given.get(i).copied().unwrap_or_default())
    }

    fn draw(kind: Builtin, time: f32, given: &[[f32; 4]], starts: &[f32], side: usize, pixel: impl Fn(usize, usize) -> [u8; 4]) -> Vec<[u8; 4]> {
        let pixels: Vec<_> = (0..side * side).map(|i| pixel(i % side, i / side)).collect();
        let content = Content { pixels: &pixels, columns: side, rows: side, origin: [0.; 2], density: [1.; 2] };
        let shade = BuiltinShade { kind, time, size: [side as f32; 2], arguments: arguments(given), starts, columns: starts.len(), passes: &[] };
        shade.draw(&content).unwrap().as_chunks::<4>().0.to_vec()
    }

    #[test]
    fn a_glow_is_the_same_wherever_its_view_stands() {
        let glow = |side: usize, x: usize, y: usize| {
            let block = |column: usize, row: usize| {
                let (column, row) = (column.wrapping_sub(x), row.wrapping_sub(y));
                if column < 6 && row < 4 && column != row { RED } else { EMPTY }
            };
            draw(Builtin::Glow, 0., &[[1.; 4], [8., 0., 0., 0.]], &[], side, block)
        };
        let middle = glow(48, 20, 22);
        assert!(middle[22 * 48 + 14][3] > 0 && middle[22 * 48 + 20][3] > 0);
        for (side, x, y) in [(48, 0, 0), (48, 42, 44), (48, 3, 40), (12, 0, 5), (12, 6, 8), (7, 1, 3)] {
            let moved = glow(side, x, y);
            for row in 0..side {
                for column in 0..side {
                    let from = (row + 22).checked_sub(y).zip((column + 20).checked_sub(x)).filter(|(row, column)| *row < 48 && *column < 48);
                    let expected = from.map_or(EMPTY, |(row, column)| middle[row * 48 + column]);
                    assert_eq!(moved[row * side + column], expected, "{side} {x} {y} {column} {row}");
                }
            }
        }
    }

    #[test]
    fn color_effects_keep_the_coverage() {
        let half = |_, _| [100, 0, 0, 128];
        assert_eq!(draw(Builtin::Grayscale, 0., &[[1., 0., 0., 0.]], &[], 2, half), [[21, 21, 21, 128]; 4]);
        assert_eq!(draw(Builtin::Grayscale, 0., &[], &[], 2, half), [[100, 0, 0, 128]; 4]);
        assert_eq!(draw(Builtin::Tint, 0., &[[0., 0., 1., 1.]], &[], 2, half), [[0, 0, 128, 128]; 4]);
        assert_eq!(draw(Builtin::Tint, 0., &[[0., 0., 1., 1.], [0.5, 0., 0., 0.]], &[], 2, half), [[50, 0, 64, 128]; 4]);
        for pixel in draw(Builtin::Noise, 0.3, &[[1., 0., 0., 0.]], &[], 16, half) {
            assert!(pixel[3] == 128 && pixel[..3].iter().all(|v| *v <= 128), "{pixel:?}");
        }
        assert_eq!(draw(Builtin::Noise, 0.3, &[], &[], 8, |_, _| EMPTY), [EMPTY; 64]);
    }

    #[test]
    fn a_shimmer_crosses_the_view_and_leaves_it() {
        let bright = |time: f32| {
            let row = draw(Builtin::Shimmer, time, &[[0.; 4], [0.2, 0., 0., 0.], [1., 0., 0., 0.]], &[], 40, |_, _| RED);
            (0..40).filter(|x| row[*x][1] > 60).collect::<Vec<_>>()
        };
        let (early, late) = (bright(0.4), bright(0.7));
        assert!(!early.is_empty() && !late.is_empty() && early[0] < late[0], "{early:?} {late:?}");
        assert!(bright(0.).is_empty());
        assert_eq!(bright(0.4), bright(5.4));
    }

    #[test]
    fn a_wave_moves_rows_and_shows_nothing_outside_the_content() {
        let given = [[4., 0., 0., 0.], [1e6, 0., 0., 0.], [1., 0., 0., 0.]];
        let row = |_, y| if y == 10 { RED } else { EMPTY };
        let shown = draw(Builtin::Wave, TAU / 4., &given, &[], 20, row);
        assert_eq!((shown[6 * 20 + 5], shown[10 * 20 + 5]), (RED, EMPTY));
        let full = draw(Builtin::Wave, TAU / 4., &given, &[], 20, |_, _| RED);
        assert_eq!((full[15 * 20 + 5], full[17 * 20 + 5]), (RED, EMPTY));
    }

    #[test]
    fn wave_columns_match_per_pixel_sampling() {
        let mut rng = 43u32;
        for (columns, rows) in [(1, 1), (1, 2), (3, 5), (8, 8), (12, 17), (63, 2), (64, 3), (65, 2), (1024, 1), (16, 16), (1, 300), (127, 51)] {
            let pixels: Vec<_> = (0..columns * rows).map(|_| {
                rng = rng.wrapping_mul(1664525).wrapping_add(1013904223);
                let [r, g, b, a] = rng.to_le_bytes();
                [r.min(a), g.min(a), b.min(a), a]
            }).collect();
            for density in [[0.75, 1.25], [1., 1.], [2., 2.], [0.03125, 9.25]] {
                for origin in [[0., 0.], [0.3, -1.7], [73.25, -8.5]] {
                    let content = Content { pixels: &pixels, columns, rows, origin, density };
                    for (height, length, speed, time) in [(4., 40., 2., 0.3), (13., 19., 1.5, 0.8), (-4., -40., -2., 1.5), (1e-38, 1e-38, 1e-38, 1e-38), (1e6, 1e6, 1e6, 1e6)] {
                        let given = [[height, 0., 0., 0.], [length, 0., 0., 0.], [speed, 0., 0., 0.]];
                        let shade = BuiltinShade { kind: Builtin::Wave, time, size: [columns as f32, rows as f32], arguments: arguments(&given), starts: &[], columns: 0, passes: &[] };
                        let expected = content.each(|[x, y], _| content.sample([x, y + (x / length * TAU + time * speed).sin() * height]));
                        assert_eq!(shade.draw(&content).unwrap(), expected);
                    }
                }
            }
        }
    }

    #[test]
    fn shimmer_matches_the_light_of_every_pixel() {
        let mut rng = 47u32;
        for (columns, rows) in [(1, 1), (15, 2), (16, 2), (17, 3), (31, 2), (32, 2), (33, 3), (127, 9), (400, 5)] {
            let pixels: Vec<_> = (0..columns * rows).map(|_| {
                rng = rng.wrapping_mul(1664525).wrapping_add(1013904223);
                rng.to_le_bytes()
            }).collect();
            for (density, origin) in [([1., 1.], [0., 0.]), ([2., 2.], [0.3, -1.7]), ([0.75, 1.25], [73.25, -8.5])] {
                let content = Content { pixels: &pixels, columns, rows, origin, density };
                let size = [columns as f32 / density[0], rows as f32 / density[1]];
                for (light, width, period) in [([1., 1., 1., 0.3], 0.35, 2.), ([1., 0.4, 0., 1.], 0.02, 1.6), ([0.2, 0.9, 1., 0.7], 3., 0.7), ([1., 1., 1., 1.], -0.2, 1.)] {
                    for step in 0..24 {
                        let time = step as f32 * 0.09;
                        let given = [light, [width, 0., 0., 0.], [period, 0., 0., 0.]];
                        let shade = BuiltinShade { kind: Builtin::Shimmer, time, size, arguments: arguments(&given), starts: &[], columns: 0, passes: &[] };
                        let (ink, width, period) = (premultiplied(shade.arguments[0], WHITE), shade.number(1, 0.35), shade.number(2, 1.6));
                        let span = (size[0] + size[1] * 0.3).max(1.);
                        let turn = time / period;
                        let band = (turn - turn.floor()) * (1. + 2. * width) - width;
                        let expected = content.each(|[x, y], color| {
                            let far = (((x + y * 0.3) / span - band).abs() / width).clamp(0., 1.);
                            let share = (1. - far * far * (3. - 2. * far)) * 0.6 * color[3];
                            lit(color, |i| ink[i] * share)
                        });
                        assert_eq!(shade.draw(&content).unwrap(), expected, "{columns}x{rows}, {density:?}, {width}, {time}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_ripple_starts_at_its_origin_and_repeats() {
        let given = [[5.5, 5.5, 1., 0.], [3., 0., 0., 0.], [15., 0., 0., 0.], [1., 0., 0., 0.], [100., 0., 0., 0.], [1., 0., 0., 0.]];
        let shown = |time: f32| draw(Builtin::Ripple, time, &given, &[], 40, |_, _| RED);
        assert_eq!(shown(0.), vec![RED; 1600]);
        let early = shown(0.1);
        assert!(early[5 * 40 + 5][1] > 30);
        assert_eq!(early[5 * 40 + 35], RED);
        assert_eq!(early, shown(1.1).iter().zip(&early).map(|(a, b)| if (0..4).all(|i| a[i].abs_diff(b[i]) <= 1) { *b } else { *a }).collect::<Vec<_>>());
    }

    #[test]
    fn blocks_show_the_content_at_their_centre() {
        let halves = |x, _| if x < 2 { RED } else { BLUE };
        let shown = draw(Builtin::Pixellate, 0., &[[4., 0., 0., 0.]], &[], 8, halves);
        assert_eq!(shown[0], [100, 0, 100, 255]);
        assert!(shown.iter().enumerate().all(|(i, pixel)| *pixel == if i % 8 < 4 { shown[0] } else { BLUE }));
    }

    #[test]
    fn pixellate_spans_match_per_pixel_sampling() {
        let mut rng = 43u32;
        for (columns, rows) in [(1, 1), (1, 300), (3, 5), (4, 4), (7, 9), (12, 17), (63, 2), (64, 3), (65, 8), (1024, 1), (16, 16), (127, 51)] {
            let pixels: Vec<_> = (0..columns * rows).map(|_| {
                rng = rng.wrapping_mul(1664525).wrapping_add(1013904223);
                let [r, g, b, a] = rng.to_le_bytes();
                [r.min(a), g.min(a), b.min(a), a]
            }).collect();
            for density in [[0.75, 1.25], [1., 1.], [2., 2.], [0.03125, 9.25], [f32::MIN_POSITIVE, 2.], [f32::MAX, f32::MAX]] {
                for origin in [[0., 0.], [0.3, -1.7], [73.25, -8.5], [f32::MAX, -f32::MAX]] {
                    let content = Content { pixels: &pixels, columns, rows, origin, density };
                    for given in [0., 0.25, 1., 2., 3., 6., 7.25, 64., -7., f32::MIN_POSITIVE, f32::MAX, f32::INFINITY, f32::NAN] {
                        let shade = BuiltinShade { kind: Builtin::Pixellate, time: 0., size: [columns as f32, rows as f32], arguments: arguments(&[[given, 0., 0., 0.]]), starts: &[], columns: 0, passes: &[] };
                        let cell = shade.number(0, 6.);
                        let expected = content.each(|position, _| content.sample(position.map(|v| (floor(v / cell) + 0.5) * cell)));
                        assert_eq!(shade.draw(&content).unwrap(), expected, "{columns}x{rows}, {origin:?}, {density:?}, {given}");
                    }
                }
            }
        }
    }

    #[test]
    fn pixellate_preserves_following_blur_passes() {
        let (columns, rows) = (32, 24);
        let pixels: Vec<_> = (0..columns * rows).map(|i| {
            let a = (i * 13 + 19) as u8;
            [(i as u8).min(a), ((i * 3) as u8).min(a), ((i * 7) as u8).min(a), a]
        }).collect();
        let content = Content { pixels: &pixels, columns, rows, origin: [0.3, -1.7], density: [1., 2.] };
        let size = [32., 12.];
        let reference = content.each(|position, _| content.sample(position.map(|v| (floor(v / 6.) + 0.5) * 6.)));
        for given in [&[1.2, 0.8, 0., 0., 0., 0., 0.][..], &[2., 1., 3., 0., 0., 0., 0., 1., 2., 4., 1., 1., 20., 8.][..]] {
            let shade = BuiltinShade { kind: Builtin::Pixellate, time: 0., size, arguments: arguments(&[[6., 0., 0., 0.]]), starts: &[], columns: 0, passes: given };
            let expected = passes::draw(reference.as_chunks().0, columns, content.origin, content.density, size, &passes::read(given));
            assert_eq!(shade.draw(&content).unwrap(), expected);
        }
    }

    #[test]
    fn a_mosaic_keeps_the_shape_of_rectangular_cells_as_it_sharpens() {
        let pixels: Vec<_> = (0..16).flat_map(|y| (0..48).map(move |x| [4 * x + 2, 8 * y + 4, 0, 255])).collect();
        let content = Content { pixels: &pixels, columns: 48, rows: 16, origin: [0., 0.], density: [1., 1.] };
        let args = arguments(&[[4., 2., 0., 0.], [0.1, 0., 0., 0.]]);
        for (time, width, height) in [(0.05, 6, 4), (0.15, 3, 2), (0.25, 1, 1)] {
            let shade = BuiltinShade { kind: Builtin::Mosaic, time, size: [48., 16.], arguments: args, starts: &[], columns: 0, passes: &[] };
            let shown = shade.draw(&content).unwrap();
            assert_eq!(shown.len(), 48 * 16 * 4);
            for (i, pixel) in shown.chunks_exact(4).enumerate() {
                let x = (i % 48) as u8 / width * width;
                let y = (i / 48) as u8 / height * height;
                assert_eq!(pixel, [4 * x + 2 * width, 8 * y + 4 * height, 0, 255], "stage {time}, pixel {i}");
            }
        }
    }

    #[test]
    fn a_mosaic_reveals_each_cell_from_its_own_start() {
        let given = [[2., 1., 0., 0.], [1., 0., 0., 0.]];
        let stripes = |x, _| if x % 4 < 2 { RED } else { BLUE };
        let shown = |time: f32| draw(Builtin::Mosaic, time, &given, &[0., 5.], 16, stripes);
        let first = shown(0.5);
        assert!(first[..4].iter().all(|pixel| *pixel == first[0]) && first[0] != RED);
        assert_eq!(first[8..16], [EMPTY; 8]);
        let sharp = shown(2.);
        assert_eq!((sharp[0], sharp[2], sharp[12]), (RED, BLUE, EMPTY));
        assert_eq!(shown(7.)[8..12], [RED, RED, BLUE, BLUE]);
    }

    fn scatter(time: f32, given: &[[f32; 4]], side: usize, pixel: impl Fn(usize, usize) -> [u8; 4]) -> Vec<[u8; 4]> {
        let block = given.first().map_or(2., |first| first[0]);
        let cells = (side as f32 / block).ceil();
        draw(Builtin::Scatter, time, given, &[cells, cells, block], side, pixel)
    }

    #[test]
    fn an_opaque_scatter_that_has_not_started_is_drawn_without_its_blocks() {
        let given = [[2., 0., 480000., 0.], [0.38, 0.16, 0.18, 9.], [-1., 0., 0., 0.], [125., 0.35, -0.3, -0.45], [-1500., -870., 0.8, 3.9], [0.32, 0.6, 0.3, 0.], [1.5, 0.25, 0.22, 0.35], [0.96, 0.09, 0., 0.]];
        for (columns, rows) in [(61, 47), (64, 33), (97, 50), (1, 1)] {
            let pixels: Vec<_> = (0..columns * rows).map(|i| [(i % 251) as u8, (i * 7 % 241) as u8, (i * 13 % 239) as u8, 255]).collect();
            for density in [1., 1.25, 1.5, 1.75, 2., 2.5, 3.] {
                let content = Content { pixels: &pixels, columns, rows, origin: [0.; 2], density: [density; 2] };
                let size = [columns as f32 / density, rows as f32 / density];
                for block in [1., 2., 2.5, 3., 4., 5., 6., 8.] {
                    let starts = [(size[0] / block).ceil(), (size[1] / block).ceil(), block];
                    let shade = BuiltinShade { kind: Builtin::Scatter, size, time: 0., arguments: arguments(&given), starts: &starts, columns: 0, passes: &[] };
                    assert!(shade.scatter_at_rest(&content) == Some(shade.scatter_pieces(&content)), "{columns}x{rows}, density {density}, block {block}");
                }
            }
        }
    }

    #[test]
    fn a_scatter_holds_the_content_before_the_front_reaches_it() {
        let given = [[4., 1., 0., 0.], [1., 0., 0., 0.], [1., 0., 0., 0.], [0.; 4], [0.; 4], [0.1, 0.1, 0., 0.]];
        let halves = |x, _| if x < 16 { RED } else { BLUE };
        assert_eq!(scatter(0., &given, 32, halves), (0..32 * 32).map(|i| halves(i % 32, 0)).collect::<Vec<_>>());
        let early = scatter(0.3, &given, 32, halves);
        assert!(early[..8].iter().all(|pixel| *pixel == EMPTY), "{:?}", &early[..8]);
        assert!(early[24..32].iter().all(|pixel| *pixel == BLUE));
        assert!(scatter(2., &given, 32, halves).iter().all(|pixel| *pixel == EMPTY));
    }

    #[test]
    fn scattered_blocks_fly_with_the_wind_and_fade() {
        let given = [[4., 1., 0., 0.], [0.; 4], [1., 0., 0., 0.], [0.; 4], [0., -40., 0., 0.], [1., 1., 0.2, 0.]];
        let dot = |x: usize, y: usize| if (12..16).contains(&x) && (16..20).contains(&y) { RED } else { EMPTY };
        let shown = scatter(0.5, &given, 32, dot);
        let ink: Vec<_> = (0..32 * 32).filter(|i| shown[*i][3] > 0).collect();
        assert!(!ink.is_empty() && ink.iter().all(|i| i / 32 >= 11 && i / 32 < 15), "{ink:?}");
        assert!(ink.iter().all(|i| shown[*i][3] < 255 && shown[*i][0] <= shown[*i][3]));
    }

    #[test]
    fn a_radial_scatter_leaves_the_centre_first() {
        let given = [[4., 1., 0., 0.], [1., 0., 0., 0.], [16., 16., 1., 0.], [0.; 4], [0.; 4], [0.1, 0.1, 0., 0.]];
        let shown = scatter(0.3, &given, 32, |_, _| RED);
        assert_eq!((shown[16 * 32 + 16], shown[0]), (EMPTY, RED));
    }

    fn scatter_block_by_block(shade: &BuiltinShade<'_>, content: &Content<'_>) -> Vec<u8> {
        let &[columns, rows, block, ..] = shade.starts else { return Vec::new() };
        let scatter = Scatter::new(shade, [columns as u32, rows as u32], block, shade.arguments[0][1] as u32);
        let mut sum = vec![CLEAR; content.pixels.len()];
        for index in 0..columns as u32 * rows as u32 {
            let origin = [(index % columns as u32) as f32 * block, (index / columns as u32) as f32 * block];
            let empty = [[0.5, 0.5], [0.25, 0.25], [0.75, 0.25], [0.25, 0.75], [0.75, 0.75]].iter().all(|at| content.sample([origin[0] + at[0] * block, origin[1] + at[1] * block])[3] <= 0.);
            let Some(piece) = scatter.piece(index, origin).filter(|piece| !empty && piece.scale > 0. && piece.alpha > 0.) else { continue };
            let half = block * piece.scale * 0.5;
            let span = |axis: usize, most: usize| {
                let edge = |v: f32| ((v * content.density[axis] + content.origin[axis]).round().max(0.) as usize).min(most);
                let from = edge(piece.center[axis] - half);
                from..edge(piece.center[axis] + half).max(from + 1).min(most)
            };
            for y in span(1, content.rows) {
                for x in span(0, content.columns) {
                    let color = content.sample(from_fn(|i| {
                        let point = ([x, y][i] as f32 + 0.5 - content.origin[i]) / content.density[i];
                        origin[i] + ((point - piece.center[i] + half) / (2. * half)).clamp(0., 1.) * block
                    }));
                    let (alpha, under) = (color[3] * piece.alpha, &mut sum[y * content.columns + x]);
                    *under = from_fn(|i| if i < 3 { (color[i] + piece.glow * color[3]).min(color[3]) * piece.alpha } else { alpha } + under[i] * (1. - alpha));
                }
            }
        }
        sum.iter().flat_map(|color| {
            let [r, g, b, a] = color.map(|v| (v.clamp(0., 1.) * 255. + 0.5) as u8);
            [r.min(a), g.min(a), b.min(a), a]
        }).collect()
    }

    #[test]
    fn a_scatter_skips_only_blocks_without_content() {
        let shade = |x: usize, y: usize| [(x * 37 + y * 11) as u8, (x * 5) as u8, (y * 23) as u8, 255];
        let padded = |x: usize, y: usize| if (14..47).contains(&x) && (15..30).contains(&y) { shade(x, y) } else { EMPTY };
        let faint = |x: usize, y: usize| if y == 9 && (5..52).contains(&x) || (9..33).contains(&y) && (28..31).contains(&x) { [1, 0, 1, 1] } else { EMPTY };
        let clear = |_: usize, _: usize| EMPTY;
        let pictures: [(&str, &dyn Fn(usize, usize) -> [u8; 4]); 4] = [("full", &shade), ("padded", &padded), ("faint", &faint), ("clear", &clear)];
        for (name, picture) in pictures {
            let pixels: Vec<_> = (0..61 * 47).map(|i| picture(i % 61, i / 61)).collect();
            for (density, origin) in [([1.; 2], [0.; 2]), ([2.; 2], [0.; 2]), ([1.5, 1.25], [0.3, -1.7]), ([2.9, 0.61], [12.5, 4.])] {
                let content = Content { pixels: &pixels, columns: 61, rows: 47, origin, density };
                let size = [61. / density[0], 47. / density[1]];
                for (block, front) in [(1., [1., 0.3, 0., 0.]), (2., [size[0] / 2., size[1] / 2., 1., 0.]), (7.3, [-0.4, 1., 0., 0.])] {
                    let given = [[block, 9., 0., 0.], [0.8, 0.3, 0.2, 3.], front, [60., 0.5, 0.2, -0.4], [20., -240., 0.8, 1.5], [0.35, 0.75, 0.6, 0.1], [1.2, 0.4, 0.7, 0.5], [0.2, 0.4, 0., 0.]];
                    let starts = [(size[0] / block).ceil(), (size[1] / block).ceil(), block, 0.];
                    for time in [0., 0.2, 0.55, 1.1] {
                        let shade = BuiltinShade { kind: Builtin::Scatter, time, size, arguments: arguments(&given), starts: &starts, columns: 0, passes: &[] };
                        let (shown, expected) = (shade.draw(&content).unwrap(), scatter_block_by_block(&shade, &content));
                        assert!(shown == expected, "{name}, {density:?}, block {block}, {time} s");
                        if time == 0. && block == 1. && density == [1.; 2] {
                            assert_eq!(shown.as_chunks().0, pixels, "{name}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn a_scatter_without_a_grid_draws_nothing() {
        let shown = draw(Builtin::Scatter, 0., &[], &[], 8, |_, _| RED);
        assert_eq!(shown, [EMPTY; 64]);
    }

    #[test]
    fn a_glow_surrounds_the_content() {
        let square = |x: usize, y: usize| if (12..20).contains(&x) && (12..20).contains(&y) { BLUE } else { EMPTY };
        let shown = draw(Builtin::Glow, 0., &[[1., 0., 0., 1.], [6., 0., 0., 0.], [1., 0., 0., 0.]], &[], 32, square);
        assert_eq!((shown[16 * 32 + 16], shown[0]), (BLUE, EMPTY));
        let (near, far) = (shown[16 * 32 + 10], shown[16 * 32 + 7]);
        assert!(near[3] > far[3] && far[3] > 0 && near[0] == near[3] && near[2] == 0, "{near:?} {far:?}");
    }

    fn ref_sample(content: &Content<'_>, position: [f32; 2]) -> Color {
        let x = position[0] * content.density[0] + content.origin[0] - 0.5;
        let y = position[1] * content.density[1] + content.origin[1] - 0.5;
        if !(x > -1. && y > -1. && x < content.columns as f32 && y < content.rows as f32) {
            return CLEAR;
        }
        let (left, top) = ((x + 1.) as i32 - 1, (y + 1.) as i32 - 1);
        let (right, bottom) = (x - left as f32, y - top as f32);
        let (above, below) = ((1. - bottom) / 255., bottom / 255.);
        let mut color = CLEAR;
        for (pixel, share) in [
            (content.texel(left, top), (1. - right) * above),
            (content.texel(left + 1, top), right * above),
            (content.texel(left, top + 1), (1. - right) * below),
            (content.texel(left + 1, top + 1), right * below),
        ] {
            for (sum, v) in color.iter_mut().zip(pixel) {
                *sum += v * share;
            }
        }
        color
    }

    fn ref_random(x: f32, y: f32) -> f32 {
        let v = (x * 12.9898 + y * 78.233).sin() * 43_758.547;
        v - floor(v)
    }

    fn ref_mix<const N: usize>(from: [f32; N], to: [f32; N], amount: f32) -> [f32; N] {
        from_fn(|i| from[i] + (to[i] - from[i]) * amount)
    }

    fn ref_draw_base(shade: &BuiltinShade<'_>, content: &Content<'_>) -> Vec<u8> {
        let each_ref = |f: &dyn Fn([f32; 2], Color) -> Color| -> Vec<u8> {
            let point = |index: usize, axis: usize| (index as f32 + 0.5 - content.origin[axis]) / content.density[axis];
            let mut out = vec![0u8; content.pixels.len() * 4];
            for (y, (row_out, row_in)) in out
                .as_chunks_mut::<4>()
                .0
                .chunks_exact_mut(content.columns)
                .zip(content.pixels.chunks_exact(content.columns))
                .enumerate()
            {
                for (x, (dst, src)) in row_out.iter_mut().zip(row_in).enumerate() {
                    let c = src.map(|v| f32::from(v) / 255.);
                    let [r, g, b, a] = f([point(x, 0), point(y, 1)], c).map(|v| (v * 255. + 0.5) as u8);
                    *dst = [r.min(a), g.min(a), b.min(a), a];
                }
            }
            out
        };
        match shade.kind {
            Builtin::Grayscale => {
                let amount = shade.arguments[0][0].clamp(0., 1.);
                each_ref(&|_, [r, g, b, a]| {
                    let gray = r * GRAY[0] + g * GRAY[1] + b * GRAY[2];
                    ref_mix([r, g, b, a], [gray, gray, gray, a], amount)
                })
            }
            Builtin::Tint => {
                let ([r, g, b, _], amount) = (premultiplied(shade.arguments[0], CLEAR), shade.number(1, 1.).clamp(0., 1.));
                each_ref(&|_, color| ref_mix(color, [r * color[3], g * color[3], b * color[3], color[3]], amount))
            }
            Builtin::Shimmer => {
                let (light, width, period) = (premultiplied(shade.arguments[0], WHITE), shade.number(1, 0.35), shade.number(2, 1.6));
                let span = (shade.size[0] + shade.size[1] * 0.3).max(1.);
                let turn = shade.time / period;
                let band = (turn - turn.floor()) * (1. + 2. * width) - width;
                each_ref(&|[x, y], color| {
                    let far = (((x + y * 0.3) / span - band).abs() / width).clamp(0., 1.);
                    let share = (1. - far * far * (3. - 2. * far)) * 0.6 * color[3];
                    lit(color, |i| light[i] * share)
                })
            }
            Builtin::Noise => {
                let (amount, tick) = (shade.number(0, 0.08).clamp(0., 1.), shade.tick());
                each_ref(&|position, color| {
                    let [x, y]: [f32; 2] = from_fn(|i| floor(position[i] * content.density[i]) + tick);
                    let grain = (ref_random(x, y) - 0.5) * amount * color[3];
                    lit(color, |_| grain)
                })
            }
            Builtin::Wave => {
                let (height, length, speed) = (shade.number(0, 4.), shade.number(1, 40.), shade.number(2, 2.));
                each_ref(&|[x, y], _| ref_sample(content, [x, y + (x / length * TAU + shade.time * speed).sin() * height]))
            }
            Builtin::Ripple => {
                let [x, y, given, _] = shade.arguments[0];
                let origin = if given > 0. { [x, y] } else { shade.size.map(|v| v / 2.) };
                let (height, frequency, decay) = (shade.number(1, 12.), shade.number(2, 15.), shade.number(3, 8.));
                let (speed, elapsed) = (shade.number(4, 1200.), shade.time % shade.number(5, 1.2));
                content.map_pixels(|position, color| {
                    let away: [f32; 2] = from_fn(|i| position[i] - origin[i]);
                    let far = length(away);
                    let t = elapsed - far / speed;
                    if t <= 0. {
                        return color;
                    }
                    let rise = (frequency * t).sin() * (-decay * t).exp();
                    let push = if far > 0. { height * rise / far } else { 0. };
                    let [r, g, b, a] = ref_sample(content, from_fn(|i| position[i] + away[i] * push));
                    let light = 0.3 * rise * a;
                    [r + light, g + light, b + light, a].map(|v| (v * 255. + 0.5) as u8)
                })
            }
            Builtin::Pixellate => {
                let cell = shade.number(0, 6.);
                each_ref(&|position, _| ref_sample(content, position.map(|v| (floor(v / cell) + 0.5) * cell)))
            }
            Builtin::Glow => {
                let (light, radius, strength) = (premultiplied(shade.arguments[0], WHITE), shade.number(1, 6.).clamp(1., 24.), shade.number(2, 0.8).clamp(0., 2.));
                let mut taps = Vec::with_capacity(RINGS * RAYS * 4);
                let mut total = 0.;
                for ring in 1..=RINGS {
                    let (reach, weight) = (radius * ring as f32 / RINGS as f32, 1. - (ring - 1) as f32 * 0.3);
                    for ray in 0..RAYS {
                        let (sin, cos) = ((ray as f32 + ring as f32 * 0.5) * TAU / RAYS as f32).sin_cos();
                        let (x, y) = (cos * reach * content.density[0], sin * reach * content.density[1]);
                        let (left, top) = (floor(x), floor(y));
                        let (across, down) = (x - left, y - top);
                        for (dx, dy, share) in [(0, 0, (1. - across) * (1. - down)), (1, 0, across * (1. - down)), (0, 1, (1. - across) * down), (1, 1, across * down)] {
                            taps.push((left as isize + dx, top as isize + dy, share * weight));
                        }
                        total += weight;
                    }
                }
                let alphas: Vec<f32> = content.pixels.iter().map(|p| f32::from(p[3])).collect();
                let mut near = vec![0.0f32; content.columns];
                let mut out = Vec::with_capacity(content.pixels.len() * 4);
                for (y, row) in content.pixels.chunks_exact(content.columns).enumerate() {
                    near.fill(0.);
                    for &(dx, dy, share) in &taps {
                        let Some(from) = y.checked_add_signed(dy).filter(|f| *f < content.rows) else { continue };
                        let src = &alphas[from * content.columns..(from + 1) * content.columns];
                        for (x, n) in near.iter_mut().enumerate().take(content.columns) {
                            let Some(sx) = x.checked_add_signed(dx).filter(|sx| *sx < content.columns) else { continue };
                            *n += src[sx] * share;
                        }
                    }
                    for (pixel, &n) in row.iter().zip(&near) {
                        let halo = (n / total * strength * 1.5).min(255.) * (1. - f32::from(pixel[3]) / 255.);
                        let [r, g, b, a]: [u8; 4] = from_fn(|i| (f32::from(pixel[i]) + light[i] * halo + 0.5) as u8);
                        out.extend([r.min(a), g.min(a), b.min(a), a]);
                    }
                }
                out
            }
            Builtin::Scatter => scatter_block_by_block(shade, content),
            Builtin::Mosaic => shade.mosaic(content),
            Builtin::Identity => content.pixels.as_flattened().to_vec(),
        }
    }

    #[test]
    fn randomized_builtin_effects_match_scalar_reference_bit_for_bit() {
        let mut seed: u64 = 0x9e37_79b9_7f4a_7c15;
        let mut next = || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            seed
        };
        let rf = |n: u64, lo: f32, hi: f32| lo + ((n >> 40) as f32 / ((1u32 << 24) as f32)) * (hi - lo);
        let kinds = [
            Builtin::Grayscale,
            Builtin::Tint,
            Builtin::Shimmer,
            Builtin::Noise,
            Builtin::Wave,
            Builtin::Ripple,
            Builtin::Pixellate,
            Builtin::Glow,
            Builtin::Scatter,
        ];
        for case in 0..360 {
            let kind = kinds[case % kinds.len()];
            let (w, h) = if case % 9 == 0 && kind != Builtin::Scatter {
                (160 + (next() % 48) as usize, 120 + (next() % 40) as usize)
            } else if kind == Builtin::Scatter {
                (20 + (next() % 56) as usize, 20 + (next() % 48) as usize)
            } else {
                (1 + (next() % 80) as usize, 1 + (next() % 64) as usize)
            };
            let mode = next() % 4;
            let pixels: Vec<[u8; 4]> = (0..w * h)
                .map(|idx| {
                    let x = idx % w;
                    let y = idx / w;
                    let v = next();
                    if mode == 0 && !(x >= w / 4 && x < w * 3 / 4 && y >= h / 4 && y < h * 3 / 4) {
                        return EMPTY;
                    }
                    if mode == 1 && (x + y).is_multiple_of(3) {
                        return EMPTY;
                    }
                    if mode == 2 && (x < w / 2) {
                        return EMPTY;
                    }
                    let a = if next().is_multiple_of(2) { 255 } else { ((v >> 56) & 255) as u8 };
                    [(((v >> 48) & 255) as u8).min(a), (((v >> 40) & 255) as u8).min(a), (((v >> 32) & 255) as u8).min(a), a]
                })
                .collect();
            let density = [[1., 1.], [2., 2.], [1.5, 1.25], [0.75, 1.5]][(next() % 4) as usize];
            let origin = [[0., 0.], [0.3, -1.7], [4.5, 2.25]][(next() % 3) as usize];
            let size = [w as f32 / density[0], h as f32 / density[1]];
            let content = Content { pixels: &pixels, columns: w, rows: h, origin, density };
            let time = rf(next(), 0., 1.8);
            let mut starts = Vec::new();
            let given = match kind {
                Builtin::Grayscale => arguments(&[[rf(next(), 0., 1.), 0., 0., 0.]]),
                Builtin::Tint => arguments(&[
                    [rf(next(), 0., 1.), rf(next(), 0., 1.), rf(next(), 0., 1.), rf(next(), 0., 1.)],
                    [rf(next(), 0., 1.), 0., 0., 0.],
                ]),
                Builtin::Shimmer => arguments(&[
                    [rf(next(), 0., 1.), rf(next(), 0., 1.), rf(next(), 0., 1.), rf(next(), 0., 1.)],
                    [rf(next(), 0.05, 1.5), 0., 0., 0.],
                    [rf(next(), 0.4, 2.5), 0., 0., 0.],
                ]),
                Builtin::Noise => arguments(&[[rf(next(), 0., 1.), 0., 0., 0.]]),
                Builtin::Wave => arguments(&[
                    [rf(next(), -12., 12.), 0., 0., 0.],
                    [rf(next(), 4., 80.), 0., 0., 0.],
                    [rf(next(), -3., 3.), 0., 0., 0.],
                ]),
                Builtin::Ripple => arguments(&[
                    [rf(next(), 0., size[0]), rf(next(), 0., size[1]), if next().is_multiple_of(2) { 1. } else { 0. }, 0.],
                    [rf(next(), 1., 18.), 0., 0., 0.],
                    [rf(next(), 4., 24.), 0., 0., 0.],
                    [rf(next(), 1., 12.), 0., 0., 0.],
                    [rf(next(), 80., 1400.), 0., 0., 0.],
                    [rf(next(), 0.5, 2.0), 0., 0., 0.],
                ]),
                Builtin::Pixellate => arguments(&[[rf(next(), 1., 12.), 0., 0., 0.]]),
                Builtin::Glow => arguments(&[
                    [rf(next(), 0., 1.), rf(next(), 0., 1.), rf(next(), 0., 1.), rf(next(), 0.1, 1.)],
                    [rf(next(), 1., 16.), 0., 0., 0.],
                    [rf(next(), 0.1, 2.0), 0., 0., 0.],
                ]),
                Builtin::Scatter => {
                    let block = [2., 3., 4., 5.][(next() % 4) as usize];
                    let cols = (size[0] / block).ceil().max(1.);
                    let rows = (size[1] / block).ceil().max(1.);
                    starts = vec![cols, rows, block];
                    let salt = (1 + next() % 50) as f32;
                    arguments(&[
                        [block, salt, 0., 0.],
                        [rf(next(), 0.2, 0.8), rf(next(), 0., 0.4), rf(next(), 0., 0.3), rf(next(), 0., 6.)],
                        [rf(next(), -1., 1.), rf(next(), -1., 1.), if next().is_multiple_of(3) { 1. } else { 0. }, 0.],
                        [rf(next(), 0., 80.), rf(next(), 0., 1.), rf(next(), -0.5, 0.5), rf(next(), -0.5, 0.5)],
                        [rf(next(), -120., 120.), rf(next(), -180., 80.), rf(next(), 0., 1.), rf(next(), 0., 3.)],
                        [rf(next(), 0.2, 0.7), rf(next(), 0.4, 1.0), rf(next(), 0., 0.7), rf(next(), 0., 0.2)],
                        [rf(next(), 0.5, 1.5), rf(next(), 0.2, 1.0), rf(next(), 0., 0.6), rf(next(), 0.2, 1.0)],
                        [rf(next(), 0., 0.3), rf(next(), 0.1, 0.5), 0., 0.],
                    ])
                }
                _ => arguments(&[]),
            };
            let shade = BuiltinShade { kind, time, size, arguments: given, starts: &starts, columns: 0, passes: &[] };
            let got = shade.draw_base(&content).unwrap();
            let want = ref_draw_base(&shade, &content);
            assert_eq!(got, want, "shade mismatch case={case} kind={kind:?} {w}x{h} density={density:?} mode={mode}");
        }
    }

    #[test]
    fn wave_columns_q22_matches_scalar_reference_on_edges() {
        let mut seed = 0x517c_c1b7_2722_0a95u64;
        let mut next = || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            seed
        };
        for &(columns, rows) in &[(1, 8), (2, 9), (7, 12), (17, 13), (63, 19), (64, 20), (65, 25), (127, 51)] {
            let pixels: Vec<[u8; 4]> = (0..columns * rows)
                .map(|_| next().to_le_bytes()[..4].try_into().unwrap())
                .collect();
            for &density in &[[1., 1.], [2., 2.], [0.5, 0.5], [1.5, 1.25]] {
                for &origin in &[[0., 0.], [-0.0, 0.0], [0.3, -1.7], [100., -50.]] {
                    let content = Content { pixels: &pixels, columns, rows, origin, density };
                    for &(height, length, speed, time) in &[
                        (4., 40., 2., 0.),
                        (4., 40., 2., 0.3),
                        (4., 4., 1., 0.),
                        (0.0001, 10., 1., 0.25),
                        (-8.5, 17., -1.5, 1.2),
                        (1e6, 40., 2., 0.3),
                        (4., f32::INFINITY, 2., 0.3),
                        (f32::NAN, 40., 2., 0.3),
                        (4., 40., f32::NAN, 0.3),
                        (4., 40., 2., f32::INFINITY),
                    ] {
                        let given = [[height, 0., 0., 0.], [length, 0., 0., 0.], [speed, 0., 0., 0.]];
                        let shade = BuiltinShade {
                            kind: Builtin::Wave,
                            time,
                            size: [columns as f32, rows as f32],
                            arguments: arguments(&given),
                            starts: &[],
                            columns: 0,
                            passes: &[],
                        };
                        let expected = content.each(|[x, y], _| {
                            content.sample([x, y + (x / length * TAU + time * speed).sin() * height])
                        });
                        assert_eq!(
                            shade.draw_base(&content).unwrap(),
                            expected,
                            "wave mismatch {columns}x{rows} d={density:?} o={origin:?} h={height} l={length} s={speed} t={time}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn tint_fast_path_matches_reference_across_sizes_alphas_and_edges() {
        const PART: f32 = 1.0 / 255.0;
        const COARSE: f32 = f32::from_bits(PART.to_bits() & !0xff);
        const FINE: f32 = (1.0 / 255.0 - COARSE as f64) as f32;
        for ab in 0..=255u8 {
            let f = f32::from(ab);
            assert_eq!((f * COARSE + f * FINE).to_bits(), (f / 255.0).to_bits());
            assert_eq!((f / 255. * 255. + 0.5) as u8, ab);
        }
        let baseline_tint = |shade: &BuiltinShade<'_>, content: &Content<'_>| -> Vec<u8> {
            let ([tr, tg, tb, _], amount) =
                (premultiplied(shade.arguments[0], CLEAR), shade.number(1, 1.).clamp(0., 1.));
            let mut out = vec![0u8; content.pixels.len() * 4];
            for (pixel, &[rb, gb, bb, ab]) in out.as_chunks_mut::<4>().0.iter_mut().zip(content.pixels) {
                let r = f32::from(rb) / 255.;
                let g = f32::from(gb) / 255.;
                let b = f32::from(bb) / 255.;
                let a = f32::from(ab) / 255.;
                let or = ((r + (tr * a - r) * amount) * 255. + 0.5) as u8;
                let og = ((g + (tg * a - g) * amount) * 255. + 0.5) as u8;
                let ob = ((b + (tb * a - b) * amount) * 255. + 0.5) as u8;
                let oa = (a * 255. + 0.5) as u8;
                *pixel = [or.min(oa), og.min(oa), ob.min(oa), oa];
            }
            out
        };
        let edge_colors: [Color; 9] = [
            [0.0, 0.0, 0.0, 0.0],
            [0.2, 0.55, 0.9, 0.85],
            [1.0, 1.0, 1.0, 1.0],
            [f32::NAN, 0.5, 0.25, 1.0],
            [f32::INFINITY, f32::NEG_INFINITY, -0.0, 0.5],
            [0.3, 0.7, 0.1, f32::NAN],
            [0.3, 0.7, 0.1, f32::INFINITY],
            [2.0, -1.0, 0.5, 1.0],
            [-0.0, -0.0, -0.0, 1.0],
        ];
        let edge_amounts = [0.0, 0.25, 0.5, 0.73, 1.0, -0.5, 1.5, f32::NAN, f32::INFINITY, f32::NEG_INFINITY];
        for &(w, h) in &[(1usize, 1usize), (16, 16), (32, 31), (32, 32), (48, 32), (35, 31)] {
            for mode in 0..3 {
                let mut pixels = Vec::with_capacity(w * h);
                for i in 0..w * h {
                    let ab = match mode {
                        0 => 255,
                        1 => 0,
                        _ => match i / 16 % 4 {
                            0 => 255,
                            1 => 0,
                            _ => match i % 5 {
                                0 => 0,
                                1 => 255,
                                _ => 1 + ((i * 37) % 254) as u8,
                            },
                        },
                    };
                    let rb = ((i * 53 + 17) % 256) as u8;
                    let gb = ((i * 97 + 41) % 256) as u8;
                    let bb = ((i * 131 + 73) % 256) as u8;
                    pixels.push([rb, gb, bb, ab]);
                }
                let content = Content {
                    pixels: &pixels,
                    columns: w,
                    rows: h,
                    origin: [0.0, 0.0],
                    density: [1.0, 1.0],
                };
                for &color in &edge_colors {
                    for &amount in &edge_amounts {
                        let shade = BuiltinShade {
                            kind: Builtin::Tint,
                            time: 0.0,
                            size: [w as f32, h as f32],
                            arguments: arguments(&[color, [amount, 0.0, 0.0, 0.0]]),
                            starts: &[],
                            columns: 0,
                            passes: &[],
                        };
                        let got = shade.draw_base(&content).unwrap();
                        assert_eq!(got, baseline_tint(&shade, &content), "tint baseline mismatch {w}x{h} mode={mode} color={color:?} amount={amount}");
                        if !amount.is_nan() {
                            assert_eq!(got, ref_draw_base(&shade, &content), "tint ref mismatch {w}x{h} mode={mode} color={color:?} amount={amount}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn grayscale_fast_path_matches_reference_across_sizes_alphas_and_edges() {
        let baseline_grayscale = |shade: &BuiltinShade<'_>, content: &Content<'_>| -> Vec<u8> {
            let amount = shade.arguments[0][0].clamp(0., 1.);
            let mut out = vec![0u8; content.pixels.len() * 4];
            for (pixel, &[rb, gb, bb, ab]) in out.as_chunks_mut::<4>().0.iter_mut().zip(content.pixels) {
                let r = f32::from(rb) / 255.;
                let g = f32::from(gb) / 255.;
                let b = f32::from(bb) / 255.;
                let a = f32::from(ab) / 255.;
                let gray = r * GRAY[0] + g * GRAY[1] + b * GRAY[2];
                let or = ((r + (gray - r) * amount) * 255. + 0.5) as u8;
                let og = ((g + (gray - g) * amount) * 255. + 0.5) as u8;
                let ob = ((b + (gray - b) * amount) * 255. + 0.5) as u8;
                let oa = (a * 255. + 0.5) as u8;
                *pixel = [or.min(oa), og.min(oa), ob.min(oa), oa];
            }
            out
        };
        let edge_amounts = [
            0.0,
            -0.0,
            f32::MIN_POSITIVE,
            1e-10,
            1e-5,
            0.001,
            0.25,
            0.37,
            0.5,
            0.5_f32.next_down(),
            0.5_f32.next_up(),
            0.73,
            0.999,
            1.0_f32.next_down(),
            1.0,
            -0.5,
            1.5,
            f32::NAN,
            f32::INFINITY,
            f32::NEG_INFINITY,
        ];
        for &(w, h) in &[(1usize, 1usize), (16, 16), (32, 31), (32, 32), (48, 32), (35, 31)] {
            for mode in 0..3 {
                let mut pixels = Vec::with_capacity(w * h);
                for i in 0..w * h {
                    let ab = match mode {
                        0 => 255,
                        1 => 0,
                        _ => match i / 16 % 4 {
                            0 => 255,
                            1 => 0,
                            _ => match i % 5 {
                                0 => 0,
                                1 => 255,
                                _ => 1 + ((i * 37) % 254) as u8,
                            },
                        },
                    };
                    let rb = ((i * 53 + 17) % 256) as u8;
                    let gb = ((i * 97 + 41) % 256) as u8;
                    let bb = ((i * 131 + 73) % 256) as u8;
                    pixels.push([rb, gb, bb, ab]);
                }
                if !pixels.is_empty() {
                    pixels[0] = [0, 14, 76, 255];
                }
                let content = Content {
                    pixels: &pixels,
                    columns: w,
                    rows: h,
                    origin: [0.0, 0.0],
                    density: [1.0, 1.0],
                };
                for &amount in &edge_amounts {
                    let shade = BuiltinShade {
                        kind: Builtin::Grayscale,
                        time: 0.0,
                        size: [w as f32, h as f32],
                        arguments: arguments(&[[amount, 0.0, 0.0, 0.0]]),
                        starts: &[],
                        columns: 0,
                        passes: &[],
                    };
                    let got = shade.draw_base(&content).unwrap();
                    assert_eq!(got, baseline_grayscale(&shade, &content), "grayscale baseline mismatch {w}x{h} mode={mode} amount={amount}");
                    if !amount.is_nan() {
                        assert_eq!(got, ref_draw_base(&shade, &content), "grayscale ref mismatch {w}x{h} mode={mode} amount={amount}");
                    }
                }
            }
        }
        let mut boundary_pixels = Vec::with_capacity(256 * 4);
        for g in 0..=255u8 {
            boundary_pixels.push([0, g, 76, 255]);
            boundary_pixels.push([g, g, g, 255]);
            boundary_pixels.push([255, g, 0, g]);
            boundary_pixels.push([g, 0, 255, 128]);
        }
        let boundary_content = Content {
            pixels: &boundary_pixels,
            columns: 32,
            rows: 32,
            origin: [0.0, 0.0],
            density: [1.0, 1.0],
        };
        for &amount in &[0.0, 0.25, 0.37, 0.5, 0.73, 1.0] {
            let shade = BuiltinShade {
                kind: Builtin::Grayscale,
                time: 0.0,
                size: [32.0, 32.0],
                arguments: arguments(&[[amount, 0.0, 0.0, 0.0]]),
                starts: &[],
                columns: 0,
                passes: &[],
            };
            assert_eq!(shade.draw_base(&boundary_content).unwrap(), baseline_grayscale(&shade, &boundary_content));
        }
    }
}
